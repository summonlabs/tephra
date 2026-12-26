//! Keeps what goes between a phone and this PC from everyone else on the network. The connection is plain http, as a phone
//! takes https only with a certificate that it was made to trust.
//!
//! Each time a page connects, both sides draw a new secret and agree on two keys with X25519, one for each direction. The
//! keys are never sent and are gone when Tephra ends. From then on everything is sealed with ChaCha20-Poly1305 under a number
//! that is used once, so what was recorded can neither be read, nor changed, nor sent a second time.
//! src/sealed.ts is the other side.
use chacha20poly1305::{aead::{Aead, KeyInit, Payload}, ChaCha20Poly1305, Nonce};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use x25519_dalek::{PublicKey, StaticSecret};

/// So many lines are kept. The one that was silent longest makes room.
const MOST: usize = 64;
/// Requests may overtake each other by so many.
const BEHIND: u64 = 1024;

struct Line {
    up: ChaCha20Poly1305,
    down: ChaCha20Poly1305,
    used: BTreeSet<u64>,
    last: Instant,
    /// Whether a linked device was heard on it, which may send long requests.
    known: bool,
}
static LINES: Mutex<BTreeMap<String, Line>> = Mutex::new(BTreeMap::new());
fn lines() -> MutexGuard<'static, BTreeMap<String, Line>> { LINES.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }
fn unhex(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() { return None; }
    let mut out = [0; 32];
    for (n, b) in out.iter_mut().enumerate() { *b = u8::from_str_radix(&s[2 * n..2 * n + 2], 16).ok()?; }
    Some(out)
}

/// The key for one direction.
fn key(way: &str, shared: &[u8; 32], phone: &[u8; 32], pc: &[u8; 32]) -> [u8; 32] {
    Sha256::digest([b"tephra 1 ", way.as_bytes(), shared, phone, pc].concat()).into()
}
fn nonce(n: u64) -> Nonce {
    let mut b = [0; 12];
    b[4..].copy_from_slice(&n.to_be_bytes());
    Nonce::from(b)
}
/// What a seal also vouches for: that this is the request, on this line, with this number.
fn about(id: &str, n: u64) -> Vec<u8> { format!("{id} {n}").into_bytes() }

fn agree(mine: [u8; 32], theirs: [u8; 32]) -> Option<(Line, [u8; 32])> {
    let mine = StaticSecret::from(mine);
    let open = PublicKey::from(&mine).to_bytes();
    let shared = mine.diffie_hellman(&PublicKey::from(theirs));
    if !shared.was_contributory() { return None; }
    let cipher = |way| ChaCha20Poly1305::new(&key(way, shared.as_bytes(), &theirs, &open).into());
    Some((Line { up: cipher("up"), down: cipher("down"), used: BTreeSet::new(), last: Instant::now(), known: false }, open))
}

/// Opens a line to a page that sent its open key. Returns the line's name and this side's open key.
pub fn hello(theirs: &str) -> Option<(String, String)> {
    let (mut mine, mut id) = ([0; 32], [0; 16]);
    getrandom::fill(&mut mine).and_then(|_| getrandom::fill(&mut id)).ok()?;
    let (line, open) = agree(mine, unhex(theirs)?)?;
    let id = hex(&id);
    let mut all = lines();
    if all.len() >= MOST {
        // Whoever opens many lines must not push out a linked phone.
        let oldest = all.iter().min_by_key(|(_, l)| (l.known, l.last)).map(|(id, _)| id.clone());
        oldest.and_then(|id| all.remove(&id));
    }
    all.insert(id.clone(), line);
    Some((id, hex(&open)))
}

/// Whether a line is open, and if so, whether a linked device uses it.
pub fn line(id: &str) -> Option<bool> { lines().get(id).map(|l| l.known) }

/// Opens a request. None if the line is not known, the seal is broken or the number was used before.
pub fn open(id: &str, n: u64, sealed: &[u8]) -> Option<Vec<u8>> {
    let mut all = lines();
    let line = all.get_mut(id)?;
    let newest = line.used.last().copied().unwrap_or(0);
    if line.used.contains(&n) || n + BEHIND < newest || n == u64::MAX { return None; }
    let said = line.up.decrypt(&nonce(n), Payload { msg: sealed, aad: &about(id, n) }).ok()?;
    line.used.insert(n);
    let floor = n.max(newest).saturating_sub(BEHIND);
    line.used = line.used.split_off(&floor);
    line.last = Instant::now();
    Some(said)
}

/// Notes whether the device on a line is linked.
pub fn know(id: &str, known: bool) { if let Some(l) = lines().get_mut(id) { l.known = known; } }

/// Seals the answer to a request, under that request's number.
pub fn seal(id: &str, n: u64, answer: &[u8]) -> Option<Vec<u8>> {
    lines().get(id)?.down.encrypt(&nonce(n), Payload { msg: answer, aad: &about(id, n) }).ok()
}

pub fn hang_up() { lines().clear(); }

#[cfg(test)]
mod tests {
    use super::*;

    /// The page's side of a line, as src/sealed.ts has it.
    fn page() -> (String, ChaCha20Poly1305, ChaCha20Poly1305) {
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).unwrap();
        let mine = StaticSecret::from(secret);
        let open = PublicKey::from(&mine).to_bytes();
        let (id, pc) = hello(&hex(&open)).unwrap();
        let pc = unhex(&pc).unwrap();
        let shared = mine.diffie_hellman(&PublicKey::from(pc));
        let cipher = |way| ChaCha20Poly1305::new(&key(way, shared.as_bytes(), &open, &pc).into());
        (id, cipher("up"), cipher("down"))
    }

    #[test]
    fn a_line_carries_each_request_once() {
        let (id, up, down) = page();
        let send = |n: u64, text: &str| up.encrypt(&nonce(n), Payload { msg: text.as_bytes(), aad: &about(&id, n) }).unwrap();
        let one = send(1, "hello");
        assert!(!String::from_utf8_lossy(&one).contains("hello"));
        assert_eq!(open(&id, 1, &one).unwrap(), b"hello");
        assert!(open(&id, 1, &one).is_none(), "recorded and sent again");
        assert!(open(&id, 2, &one).is_none(), "under another number");
        // They may overtake each other.
        assert!(open(&id, 5, &send(5, "later")).is_some() && open(&id, 4, &send(4, "earlier")).is_some());
        let mut bent = send(6, "x");
        bent[0] ^= 1;
        assert!(open(&id, 6, &bent).is_none(), "changed on the way");
        assert!(open(&id, 6, &send(6, "x")).is_some(), "a broken one uses up no number");
        assert!(open(&id, 5000, &send(5000, "x")).is_some() && open(&id, 7, &send(7, "x")).is_none(), "far too late");
        assert!(lines()[&id].used.len() <= BEHIND as usize + 1);
        let back = seal(&id, 1, b"answer").unwrap();
        assert_eq!(down.decrypt(&nonce(1), Payload { msg: &back[..], aad: &about(&id, 1) }).unwrap(), b"answer");
        // Another line has other keys.
        let (other, ..) = page();
        assert!(open(&other, 1, &one).is_none() && open("none", 1, &one).is_none());
    }

    #[test]
    fn a_bad_key_opens_no_line() {
        for bad in ["", "zz", &"0".repeat(64), &"é".repeat(32)] { assert!(hello(bad).is_none(), "{bad}"); }
    }

    /// The figures come from the libraries the page uses, so both sides agree on every byte.
    #[test]
    fn both_sides_agree() {
        let phone = PublicKey::from(&StaticSecret::from([7; 32])).to_bytes();
        let (line, pc) = agree([9; 32], phone).unwrap();
        let sealed = line.up.encrypt(&nonce(258), Payload { msg: "Tephra é".as_bytes(), aad: &about("abc", 258) }).unwrap();
        assert_eq!(hex(&pc), "57db4b359f23ae5e146e4e2512056704722506348c150c14753d0c933d04d421");
        assert_eq!(hex(&sealed), "bcc385d39fb3890f3801fbef46b880f6e64e755fa2d9f0358d");
    }
}
