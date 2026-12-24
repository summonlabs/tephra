//! Tephra in a browser on this PC, and on a phone if the user wants that.
//!
//! It is the same interface as in the window. The window gives its state here in parts, a page fetches those that changed,
//! and what the user does there is passed to the window, which does it. Other web pages must not give orders, since Tephra
//! can run commands: so a request must name this very address, and carry a header no other page may send. Another device
//! makes itself a long random key, and gets in only once the user has linked that key on this PC.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{ipc::Channel, AppHandle};

const PORT: u16 = 7777;
/// The longest request, with room for several pictures.
const LARGEST: u64 = 48 << 20;
/// How long a page waits for news before it asks again.
const PATIENCE: Duration = Duration::from_secs(20);

struct Live {
    /// Goes up each time the address is turned on or off, which ends whatever belongs to an earlier one.
    turn: u64,
    doors: Vec<SocketAddrV4>,
    orders: Option<Channel<Value>>,
    /// The devices let in, each by the hash of its key.
    devices: Vec<String>,
    /// The window's state by the name of the part, each with the version in which it last changed.
    parts: BTreeMap<String, (u64, String)>,
    version: u64,
}
static LIVE: Mutex<Live> = Mutex::new(Live { turn: 0, doors: Vec::new(), orders: None, devices: Vec::new(), parts: BTreeMap::new(), version: 0 });
/// The threads that take calls. Each holds its port until it ends.
static DOORS: Mutex<Vec<thread::JoinHandle<()>>> = Mutex::new(Vec::new());
/// The connections that are open now, to end them when the address is turned off or changes.
static LINES: Mutex<BTreeMap<u64, TcpStream>> = Mutex::new(BTreeMap::new());
static NEWS: Condvar = Condvar::new();
static BUSY: AtomicUsize = AtomicUsize::new(0);

fn live() -> MutexGuard<'static, Live> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// A way in, and the time it belongs to.
#[derive(Clone, Copy)]
struct Door {
    turn: u64,
    at: SocketAddrV4,
}

/// The page's addresses: the one for this PC, and the one for a phone if the user wants it.
#[tauri::command(async)]
pub fn remote_start(app: AppHandle, phone: bool, devices: Vec<String>, orders: Channel<Value>) -> Result<[String; 2], String> {
    remote_stop();
    let turn = {
        let mut l = live();
        (l.orders, l.devices) = (Some(orders), devices);
        l.turn
    };
    let here = open_door(&app, Ipv4Addr::LOCALHOST, turn)?;
    if !phone {
        return Ok([here, String::new()]);
    }
    // The tests must not be reachable from outside, nor make Windows ask about it.
    let ip = if app.config().identifier.ends_with(".test") { Some(Ipv4Addr::new(127, 0, 0, 2)) } else { home_address() };
    let phone = ip.ok_or("This PC is not on a home network now, so a phone cannot reach it.".to_string()).and_then(|ip| open_door(&app, ip, turn));
    phone.map(|phone| [here, phone]).inspect_err(|_| remote_stop())
}

fn open_door(app: &AppHandle, ip: Ipv4Addr, turn: u64) -> Result<String, String> {
    let (listener, port) = (PORT..PORT + 10)
        .find_map(|p| Some((TcpListener::bind((ip, p)).ok()?, p)))
        .ok_or("Other programs use every port Tephra could take.")?;
    let door = Door { turn, at: SocketAddrV4::new(ip, port) };
    live().doors.push(door.at);
    let app = app.clone();
    let taking = thread::spawn(move || {
        for client in listener.incoming().flatten() {
            if live().turn != door.turn {
                return;
            }
            if BUSY.fetch_add(1, Ordering::Relaxed) >= 60 {
                BUSY.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let (app, id) = (app.clone(), NEXT.fetch_add(1, Ordering::Relaxed));
            if let Ok(line) = client.try_clone() {
                LINES.lock().unwrap_or_else(|e| e.into_inner()).insert(id, line);
            }
            thread::spawn(move || {
                let _ = talk(&app, client, door);
                LINES.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                BUSY.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
    DOORS.lock().unwrap_or_else(|e| e.into_inner()).push(taking);
    Ok(format!("http://{}", door.at))
}

/// Answers one request after the other, so that a page does not have to connect again for each.
fn talk(app: &AppHandle, mut client: TcpStream, door: Door) -> io::Result<()> {
    client.set_nodelay(true)?;
    client.set_read_timeout(Some(Duration::from_secs(30)))?;
    client.set_write_timeout(Some(Duration::from_secs(10)))?;
    while answer(app, &mut client, door)? {}
    Ok(())
}

#[tauri::command(async)]
pub fn remote_stop() {
    let doors = {
        let mut l = live();
        l.turn += 1;
        l.version += 1;
        (l.orders, l.devices, l.parts) = (None, Vec::new(), BTreeMap::new());
        std::mem::take(&mut l.doors)
    };
    NEWS.notify_all();
    for line in std::mem::take(&mut *LINES.lock().unwrap_or_else(|e| e.into_inner())).values() {
        let _ = line.shutdown(std::net::Shutdown::Both);
    }
    // A listener looks up only when someone calls. One that cannot be called, as its network is gone, is left behind.
    let woken = doors.iter().filter(|at| TcpStream::connect_timeout(&(**at).into(), Duration::from_millis(500)).is_ok()).count();
    let threads = std::mem::take(&mut *DOORS.lock().unwrap_or_else(|e| e.into_inner()));
    if woken == threads.len() {
        for door in threads {
            let _ = door.join();
        }
    }
}

/// The devices let in from now on. One taken off the list is out at once.
#[tauri::command]
pub fn remote_devices(devices: Vec<String>) {
    // A number is used up by the linking it was drawn for.
    NUMBERS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(who, ..)| !devices.iter().any(|d| who.starts_with(d.as_str())));
    live().devices = devices;
    NEWS.notify_all();
}

/// Parts of the window's state that changed, as JSON, and the names of those that are no more.
#[tauri::command]
pub fn remote_put(parts: HashMap<String, String>, gone: Vec<String>) {
    let mut l = live();
    l.version += 1;
    let version = l.version;
    for name in gone {
        l.parts.remove(&name);
    }
    l.parts.extend(parts.into_iter().map(|(name, json)| (name, (version, json))));
    NEWS.notify_all();
}

/// Calls the window has not answered yet.
static CALLS: Mutex<BTreeMap<u64, mpsc::Sender<String>>> = Mutex::new(BTreeMap::new());
static NEXT: AtomicU64 = AtomicU64::new(1);
/// What came of a call, as JSON.
#[tauri::command]
pub fn remote_reply(id: u64, body: String) {
    if let Some(call) = CALLS.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
        let _ = call.send(body);
    }
}

/// Tells one run of Tephra from the next, as versions start over with it.
fn run() -> u64 {
    static RUN: OnceLock<u64> = OnceLock::new();
    *RUN.get_or_init(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |t| t.as_millis() as u64))
}

/// Whether a request names this address. A page elsewhere whose name was made to point here names itself.
fn ours(host: &str, at: SocketAddrV4) -> bool {
    host == at.to_string() || (*at.ip() == Ipv4Addr::LOCALHOST && host == format!("localhost:{}", at.port()))
}

/// What a device is, as far as its browser says.
fn kind(agent: &str) -> &'static str {
    [("iPhone", "iPhone"), ("iPad", "iPad"), ("Android", "Android device"), ("Windows", "Windows PC"), ("Macintosh", "Mac or iPad"), ("Linux", "Linux PC")]
        .iter()
        .find(|(word, _)| agent.contains(word))
        .map_or("Unknown device", |(_, name)| name)
}

fn hash(key: &[u8]) -> String {
    Sha256::digest(key).iter().map(|b| format!("{b:02x}")).collect()
}

/// The numbers pages show now, by device and page. Each is drawn anew and good for one linking within a short time.
static NUMBERS: Mutex<Vec<(String, String, Instant)>> = Mutex::new(Vec::new());
const GOOD_FOR: Duration = Duration::from_secs(120);

/// The number for a page, and for how many seconds it is good.
fn number(device: &str, page: u64) -> Option<(String, u64)> {
    let who = format!("{device}/{page}");
    let mut all = NUMBERS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(_, _, since)| since.elapsed() < GOOD_FOR);
    if let Some((_, number, since)) = all.iter().find(|(w, ..)| *w == who) {
        return Some((number.clone(), (GOOD_FOR - since.elapsed().min(GOOD_FOR)).as_secs()));
    }
    // So many at once are not people. The oldest make room.
    if all.len() >= 50 {
        all.remove(0);
    }
    let n = loop {
        // Below a multiple of a million, so that every number is as likely as the next.
        let n = getrandom::u32().ok()?;
        if n < 4_294_000_000 {
            break n % 1_000_000;
        }
    };
    let number = format!("{:03} {:03}", n / 1000, n % 1000);
    all.push((who, number.clone(), Instant::now()));
    Some((number, GOOD_FOR.as_secs()))
}

/// Answers one request. True if another may follow on the same connection.
fn answer(app: &AppHandle, client: &mut TcpStream, door: Door) -> io::Result<bool> {
    let (turn, at) = (door.turn, door.at);
    let mut from = BufReader::new(Read::by_ref(client).take(LARGEST + 100_000));
    let (mut first, mut length, mut host, mut marked, mut key, mut agent, mut language) = (String::new(), 0, String::new(), false, String::new(), String::new(), String::new());
    if from.read_line(&mut first)? == 0 {
        return Ok(false);
    }
    loop {
        let mut line = String::new();
        if from.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or((&line, ""));
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().unwrap_or(usize::MAX),
            "host" => host = value.trim().to_string(),
            "x-tephra" => marked = true,
            "authorization" => key = value.trim().trim_start_matches("Bearer ").to_string(),
            "language" => language = value.trim().to_string(),
            "user-agent" => agent = value.to_string(),
            _ => {}
        }
    }
    let mut words = first.split(' ');
    let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    // Answers go out past the reader, which holds the connection.
    macro_rules! client { () => { *from.get_mut().get_mut() } }
    // A connection must not outlive the address it came in by.
    if live().turn != turn {
        return Ok(false);
    }
    if !ours(&host, at) {
        return reply(client!(), "403 Forbidden", "text/plain", "");
    }
    if method == "GET" && path != "/state" {
        // The interface itself holds nothing of the user's.
        let name = path.trim_start_matches('/');
        return match app.asset_resolver().get(if name.is_empty() { "index.html" } else { name }.to_string()) {
            Some(file) => send(client!(), "200 OK", &file.mime_type, name.starts_with("assets/"), &file.bytes),
            None => reply(client!(), "404 Not Found", "text/plain", ""),
        };
    }
    if !matches!((method, path), ("GET", "/state") | ("POST", "/do" | "/call" | "/voice")) {
        return reply(client!(), "404 Not Found", "text/plain", "");
    }
    if !marked {
        return reply(client!(), "403 Forbidden", "text/plain", "Send the header X-Tephra: 1");
    }
    // Every program on this PC could already do what Tephra can; another device needs the user's word.
    let device = (*at.ip() != Ipv4Addr::LOCALHOST).then(|| hash(key.as_bytes()));
    let known = |l: &Live| device.as_ref().is_none_or(|d| l.devices.contains(d));
    if let Some(device) = device.as_ref().filter(|_| !known(&live())) {
        // Anything but a key made by the page would be the same on many devices.
        if key.len() != 48 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return reply(client!(), "400 Bad Request", "text/plain", "");
        }
        let page = query.split('&').find_map(|p| p.strip_prefix("page=")?.parse().ok()).unwrap_or(0);
        let Some((number, left)) = number(device, page) else {
            return reply(client!(), "503 Service Unavailable", "text/plain", "");
        };
        if let Some(orders) = live().orders.as_ref() {
            let _ = orders.send(json!({ "do": "knock", "id": device, "name": kind(&agent), "number": number, "left": left }));
        }
        return reply(client!(), "401 Unauthorized", "application/json", &json!({ "number": number, "left": left }).to_string());
    }
    if method == "POST" {
        if length as u64 > LARGEST {
            return reply(client!(), "413 Content Too Large", "text/plain", "");
        }
        let mut body = vec![0; length];
        from.read_exact(&mut body)?;
        if path == "/voice" {
            let answer = match crate::voice::write_down(app, &body, Some(language)) {
                Ok(text) => json!({ "value": text }),
                Err(e) => json!({ "error": e }),
            };
            return reply(client!(), "200 OK", "application/json", &answer.to_string());
        }
        let Ok(mut order) = serde_json::from_slice::<Value>(&body) else {
            return reply(client!(), "400 Bad Request", "text/plain", "");
        };
        if path == "/do" {
            if !matches!(order["do"].as_str(), Some("send" | "open" | "new" | "stop")) {
                return reply(client!(), "400 Bad Request", "text/plain", "");
            }
            let sent = live().orders.as_ref().is_some_and(|o| o.send(order).is_ok());
            return reply(client!(), if sent { "204 No Content" } else { "503 Service Unavailable" }, "text/plain", "");
        }
        if !order["name"].is_string() {
            return reply(client!(), "400 Bad Request", "text/plain", "");
        }
        let (id, (tell, told)) = (NEXT.fetch_add(1, Ordering::Relaxed), mpsc::channel());
        (order["do"], order["id"]) = (json!("call"), json!(id));
        CALLS.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tell);
        let sent = live().orders.as_ref().is_some_and(|o| o.send(order).is_ok());
        let came = if sent { told.recv_timeout(Duration::from_secs(120)).ok() } else { None };
        CALLS.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        return match came {
            Some(body) => reply(client!(), "200 OK", "application/json", &body),
            None => reply(client!(), "503 Service Unavailable", "text/plain", ""),
        };
    }
    let asked = |name: &str| query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')?.parse::<u64>().ok()).unwrap_or(0);
    // What a page has from an earlier run is worth nothing now.
    let seen = if asked("run") == run() { asked("since") } else { 0 };
    let (l, _) = NEWS
        .wait_timeout_while(live(), PATIENCE, |l| l.turn == turn && known(l) && (l.version <= seen || l.parts.is_empty()))
        .unwrap_or_else(|e| e.into_inner());
    if l.turn != turn || !known(&l) {
        drop(l);
        return reply(client!(), "503 Service Unavailable", "text/plain", "");
    }
    let parts: Vec<String> = l.parts.iter().filter(|(_, (version, _))| *version > seen).map(|(name, (_, json))| format!("{}:{json}", Value::from(name.as_str()))).collect();
    let body = format!("{{\"run\":\"{}\",\"version\":{},\"parts\":{{{}}}}}", run(), l.version, parts.join(","));
    drop(l);
    reply(client!(), "200 OK", "application/json", &body)
}

fn reply(client: &mut impl Write, status: &str, kind: &str, body: &str) -> io::Result<bool> {
    send(client, status, kind, false, body.as_bytes())
}

/// A file whose name changes with what is in it may be kept. After a refusal the rest of the request may be unread, so the
/// connection ends there.
fn send(to: &mut impl Write, status: &str, kind: &str, keep: bool, body: &[u8]) -> io::Result<bool> {
    let on = status.starts_with('2');
    let length = if status.starts_with("204") { String::new() } else { format!("Content-Length: {}\r\n", body.len()) };
    let (cache, connection) = (if keep { "public, max-age=31536000, immutable" } else { "no-store" }, if on { "keep-alive" } else { "close" });
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\n{length}Connection: {connection}\r\nCache-Control: {cache}\r\n\
         X-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'\r\n\r\n"
    );
    to.write_all(&[head.as_bytes(), body].concat())?;
    to.flush()?;
    Ok(on)
}

/// Makes Windows let phones in, which may ask the user once. The error says what still keeps them out.
#[tauri::command(async)]
pub fn remote_let_in(app: AppHandle) -> Result<(), String> {
    if app.config().identifier.ends_with(".test") {
        return Ok(());
    }
    #[cfg(windows)]
    return let_in();
    #[cfg(not(windows))]
    Ok(())
}

#[cfg(windows)]
fn let_in() -> Result<(), String> {
    let ip = home_address().ok_or("This PC is not on a home network now, so a phone cannot reach it.")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Written inside single quotes, where only the quote itself means something.
    let exe = exe.to_string_lossy().trim_start_matches(r"\\?\").replace('\'', "''");
    let look = look(&exe, ip);
    let mut found = powershell(&look)?;
    if !found.starts_with("True") {
        // A program Windows was once told to block stays blocked whatever else allows it.
        let open = open(&exe);
        if crate::admin::is_admin() {
            powershell(&open)?;
        } else if !crate::admin::run_as_admin("powershell.exe", &format!("-NoProfile -WindowStyle Hidden -Command \"{open}\"")) {
            return Err("Windows was told not to let phones in. Turn this off and on to be asked again.".into());
        }
        // Windows says only that it has started, not that it is done.
        for _ in 0..8 {
            found = powershell(&look)?;
            if found.starts_with("True") {
                break;
            }
            thread::sleep(Duration::from_millis(500));
        }
        if !found.starts_with("True") {
            return Err("Windows Firewall still keeps phones out. If your company or another security program manages it, allow Tephra there.".into());
        }
    }
    if found.ends_with("Public") {
        return Err("Windows treats this network as public, so it keeps phones out. If it is your home network, set it to Private in Windows Settings, Network & internet, then the network's properties.".into());
    }
    Ok(())
}

/// The inbound rules in force for a program. A program without any gives none, not all.
#[cfg(windows)]
fn rules(exe: &str) -> String {
    format!("Get-NetFirewallApplicationFilter -Program '{exe}' -ErrorAction SilentlyContinue | Get-NetFirewallRule | Where-Object {{ $_.Direction -eq 'Inbound' -and $_.Enabled -eq 'True' }}")
}
/// Asks whether the program is let in, and what kind of network this is: "True Private".
#[cfg(windows)]
fn look(exe: &str, ip: Ipv4Addr) -> String {
    format!(
        "$r = @({}); $open = @($r | Where-Object Action -eq 'Allow').Count; $shut = @($r | Where-Object Action -eq 'Block').Count; \
         $net = (Get-NetIPAddress -IPAddress {ip} | Get-NetConnectionProfile).NetworkCategory; \
         [string]($open -gt 0 -and $shut -eq 0) + ' ' + $net",
        rules(exe)
    )
}
#[cfg(windows)]
fn open(exe: &str) -> String {
    format!(
        "{} | Where-Object Action -eq 'Block' | Disable-NetFirewallRule; \
         New-NetFirewallRule -DisplayName 'Tephra phone page' -Direction Inbound -Action Allow -Protocol TCP -LocalPort {PORT}-{} -RemoteAddress LocalSubnet -Profile Private -Program '{exe}'",
        rules(exe),
        PORT + 9
    )
}

#[cfg(windows)]
fn powershell(script: &str) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let done = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| format!("could not ask Windows about its firewall: {e}"))?;
    Ok(String::from_utf8_lossy(&done.stdout).trim().to_string())
}

/// This PC's address on the network its cable or Wi-Fi is on. A VPN's own address is no use to a phone.
#[cfg(windows)]
fn home_address() -> Option<Ipv4Addr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, IP_ADAPTER_ADDRESSES_LH};
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    const CABLE: u32 = 6;
    const WIFI: u32 = 71;
    let mut size = 32 * 1024u32;
    for _ in 0..3 {
        // Of u64, so that the entries are aligned.
        let mut room = vec![0u64; size as usize / 8 + 1];
        let list = room.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        // SAFETY: `list` has `size` bytes, and Windows links only entries and addresses inside it.
        unsafe {
            match GetAdaptersAddresses(AF_INET as u32, GAA_FLAG_INCLUDE_GATEWAYS, std::ptr::null(), list, &mut size) {
                0 => {}
                111 => continue, // more room is needed, and `size` now says how much
                _ => return None,
            }
            let mut at = list;
            while let Some(a) = at.as_ref() {
                at = a.Next;
                if a.OperStatus != 1 || !matches!(a.IfType, CABLE | WIFI) || a.FirstGatewayAddress.is_null() {
                    continue;
                }
                if let Some(ip) = a.FirstUnicastAddress.as_ref().map(|u| &*(u.Address.lpSockaddr as *const SOCKADDR_IN)) {
                    let ip = Ipv4Addr::from(ip.sin_addr.S_un.S_addr.to_ne_bytes());
                    if ip.is_private() {
                        return Some(ip);
                    }
                }
            }
        }
        return None;
    }
    None
}
#[cfg(not(windows))]
fn home_address() -> Option<Ipv4Addr> {
    // Sends nothing: it only makes the system choose the way out.
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:80").ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_address_is_answered() {
        let at = |ip: [u8; 4]| SocketAddrV4::new(ip.into(), 7777);
        for host in ["127.0.0.1:7777", "localhost:7777"] {
            assert!(ours(host, at([127, 0, 0, 1])), "{host}");
        }
        assert!(ours("192.168.1.5:7777", at([192, 168, 1, 5])));
        assert!(!ours("localhost:7777", at([192, 168, 1, 5])));
        for host in ["", "127.0.0.1", "127.0.0.1:7778", "evil.example:7777", "127.0.0.1.evil.example:7777"] {
            assert!(!ours(host, at([127, 0, 0, 1])), "{host}");
        }
    }

    /// Changes nothing, as -WhatIf only says what would happen. Run by hand: the answers depend on the PC.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn windows_answers() {
        let ip = home_address().unwrap();
        let exe = std::env::var("TEPHRA_EXE").unwrap_or_default();
        println!("installed: {}", powershell(&look(&exe, ip)).unwrap());
        println!("unknown: {}", powershell(&look(r"C:\it''s none.exe", ip)).unwrap());
        println!("opening: {}", powershell(&format!("{} -WhatIf; $?", open(r"C:\it''s none.exe"))).unwrap());
    }

    #[test]
    fn a_device_is_named_and_numbered() {
        assert_eq!(kind("Mozilla/5.0 (Linux; Android 16; Pixel 10)"), "Android device");
        assert_eq!(kind("curl"), "Unknown device");
        let ((one, left), (again, _)) = (number("abc", 1).unwrap(), number("abc", 1).unwrap());
        assert_eq!(left, 120);
        assert_eq!(one, again, "a page keeps its number while it waits");
        assert!(one.len() == 7 && one.chars().all(|c| c.is_ascii_digit() || c == ' '));
        let others: Vec<String> = (2..22).map(|page| number("abc", page).unwrap().0).collect();
        assert!(others.iter().filter(|n| **n == one).count() < 2 && others.iter().any(|n| *n != others[0]), "every page gets its own");
    }

    #[test]
    fn the_link_holds_an_address_a_phone_can_reach() {
        let found = home_address();
        println!("{found:?}");
        assert!(found.is_none_or(|ip| ip.is_private()));
    }
}
