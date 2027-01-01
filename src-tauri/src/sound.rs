//! The volume of this PC and the keys for music. They are meant for Windows and for no window, so none has to be named or in front.
use std::time::Duration;
use crate::ask::aside;
use windows::Win32::{Media::Audio::{eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator}, System::Com::{CoCreateInstance, CLSCTX_ALL}};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK};

/// How much louder or quieter one step is, in percent. The 2 of a keyboard are hardly heard, and a model pressed the key again and again.
const STEP: i32 = 10;
/// It gets no louder than this by itself, only with a number.
const LOUD: u32 = 80;
const HINT: &str = "An exact number is set with press volume 30, and mute, unmute and play_pause work too. ";

#[derive(Debug, PartialEq, Clone)]
pub enum Wish { By(i32), To(u32), Mute(bool), Tell, Key(u16, &'static str) }

/// What keys ask for, if they are about sound. Models have many names for them.
pub fn wish(keys: &str) -> Option<Wish> {
    let keys = keys.trim().to_lowercase();
    let mut name: String = keys.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    for start in ["vk", "xf86", "browser", "audio", "media", "system", "sound"] { if let Some(rest) = name.strip_prefix(start).filter(|r| r.len() > 3) { name = rest.into(); } }
    let name = name.strip_suffix("key").unwrap_or(&name);
    if let Some(number) = name.strip_prefix("set").unwrap_or(name).strip_prefix("volume").map(|n| n.strip_prefix("to").unwrap_or(n)).map(|n| n.strip_suffix("percent").unwrap_or(n)).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
        // 12.5 would pass for 125.
        if keys.contains(['.', ',']) { return None; }
        let n = number.parse::<u32>().unwrap_or(100).min(100);
        return Some(if keys.contains('+') { Wish::By(n as i32) } else if keys.contains('-') { Wish::By(-(n as i32)) } else { Wish::To(n) });
    }
    Some(match name {
        "volumeup" | "volup" | "raisevolume" | "increasevolume" | "louder" => Wish::By(STEP),
        "volumedown" | "voldown" | "lowervolume" | "decreasevolume" | "quieter" => Wish::By(-STEP),
        "volume" | "getvolume" => Wish::Tell,
        "mute" | "volumemute" | "volmute" => Wish::Mute(true),
        "unmute" | "volumeunmute" | "volunmute" => Wish::Mute(false),
        "playpause" | "play" | "playpausetoggle" => Wish::Key(VK_MEDIA_PLAY_PAUSE, "play and pause"),
        "next" | "nexttrack" | "tracknext" | "nextsong" => Wish::Key(VK_MEDIA_NEXT_TRACK, "the next track"),
        "previous" | "prev" | "previoustrack" | "prevtrack" | "trackprev" | "trackprevious" | "previoussong" => Wish::Key(VK_MEDIA_PREV_TRACK, "the previous track"),
        _ => return None,
    })
}

/// What is asked of Windows. Tests put something else in its place, as they must never change how loud this PC is.
pub trait Speaker {
    /// The volume in percent, and whether the sound is off.
    fn now(&self) -> Result<(u32, bool), String>;
    fn set(&mut self, percent: u32) -> Result<(), String>;
    fn mute(&mut self, off: bool) -> Result<(), String>;
    fn press(&mut self, key: u16) -> Result<(), String>;
}

/// While Tephra talks aloud, "turn it up" is most likely said about its voice, which has a volume of its own. Then nothing is changed at
/// first, and the model is told of both. Asked again within a minute, it means the PC.
pub fn of_the_voice(wishes: &[Wish], talks: bool, asked: Option<Duration>) -> Option<&'static str> {
    let louder = wishes.iter().any(|w| matches!(w, Wish::By(_) | Wish::To(_)));
    (talks && louder && asked.is_none_or(|a| a > Duration::from_secs(60))).then_some("Nothing was changed yet: you are talking aloud, so this is most likely about your voice. For that, set \"talk back volume\" with the settings tool of Tephra (100 is usual, 200 is the most, and it tells how loud it is now). If the user means the PC, Windows, music or a video, press the same again: volume_up, volume_down, or a number, such as volume 14. No command or script is needed for it. ")
}

/// Carries out what one call asks for, and says how loud it is then.
pub fn carry(speaker: &mut dyn Speaker, wishes: &[Wish]) -> Result<String, String> {
    let (mut said, mut held) = (String::new(), false);
    for w in wishes { if let Wish::Key(key, what) = w { speaker.press(*key)?; said += &format!("The key for {what} was pressed. "); } }
    let was = match speaker.now() {
        Ok(was) => was,
        // A key for music needs no answer about the volume.
        Err(_) if !said.is_empty() && wishes.iter().all(|w| matches!(w, Wish::Key(..))) => return Ok(said),
        Err(why) => return Err(said + &why),
    };
    let (mut level, mut off) = was;
    for w in wishes { match w {
        Wish::By(n) => {
            let wanted = (level as i32 + n).clamp(0, 100) as u32;
            let most = LOUD.max(level);
            held |= wanted > most;
            level = wanted.min(most);
            // Who wants it louder wants to hear it.
            if *n > 0 { off = false; }
        }
        Wish::To(n) => { level = *n; if *n > 0 { off = false; } }
        Wish::Mute(on) => off = *on,
        Wish::Tell | Wish::Key(..) => {}
    } }
    if level != was.0 { speaker.set(level)?; }
    if off != was.1 { speaker.mute(off)?; }
    let now = speaker.now()?;
    said += &format!("The volume of this PC is {} percent", now.0);
    if now.0 != was.0 { said += &format!(", it was {}", was.0); }
    said += if now.1 { ", and the sound is off (muted). unmute turns it on. " } else if was.1 { ", and the sound is on again. " } else { ", and the sound is on. " };
    // Said here and not in the description of the tool, which every job would have to read: one sentence more there, and a long game went worse.
    if wishes.iter().any(|w| matches!(w, Wish::By(_) | Wish::Tell)) && !held { said += HINT; }
    if held { said += &format!("It goes above {LOUD} only with a number the user names, such as: volume 90. "); }
    Ok(said)
}

/// The speakers that Windows plays through now.
pub struct Real;
fn real<T: Send + 'static>(f: impl FnOnce(&IAudioEndpointVolume) -> windows::core::Result<T> + Send + 'static) -> Result<T, String> {
    aside(move || unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        f(&all.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.Activate(CLSCTX_ALL, None).ok()?).ok()
    }).ok_or_else(|| "Windows did not answer about the volume. This PC may have no speakers or headphones connected.".into())
}
impl Speaker for Real {
    fn now(&self) -> Result<(u32, bool), String> { real(|v| unsafe { Ok(((v.GetMasterVolumeLevelScalar()? * 100.0).round() as u32, v.GetMute()?.as_bool())) }) }
    fn set(&mut self, percent: u32) -> Result<(), String> { real(move |v| unsafe { v.SetMasterVolumeLevelScalar(percent.min(100) as f32 / 100.0, std::ptr::null()) }) }
    fn mute(&mut self, off: bool) -> Result<(), String> { real(move |v| unsafe { v.SetMute(off, std::ptr::null()) }) }
    fn press(&mut self, key: u16) -> Result<(), String> {
        let one = |up: bool| {
            let mut i: INPUT = unsafe { std::mem::zeroed() };
            i.r#type = INPUT_KEYBOARD;
            i.Anonymous.ki = KEYBDINPUT { wVk: key, wScan: 0, dwFlags: KEYEVENTF_EXTENDEDKEY | if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 };
            i
        };
        let both = [one(false), one(true)];
        if unsafe { SendInput(2, both.as_ptr(), size_of::<INPUT>() as i32) } == 2 { Ok(()) } else { Err("Windows did not take that key. ".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Toy { level: u32, off: bool, keys: Vec<u16>, silent: bool }
    impl Speaker for Toy {
        fn now(&self) -> Result<(u32, bool), String> { if self.silent { Err("no speakers".into()) } else { Ok((self.level, self.off)) } }
        fn set(&mut self, percent: u32) -> Result<(), String> { self.level = percent; Ok(()) }
        fn mute(&mut self, off: bool) -> Result<(), String> { self.off = off; Ok(()) }
        fn press(&mut self, key: u16) -> Result<(), String> { self.keys.push(key); Ok(()) }
    }
    fn toy(level: u32, off: bool) -> Toy { Toy { level, off, keys: vec![], silent: false } }

    #[test]
    fn the_names_a_model_uses_are_known() {
        for k in ["volume_up", "volumeup", "Volume Up", "VK_VOLUME_UP", "AudioVolumeUp", "XF86AudioRaiseVolume", "volup", "media_volume_up"] { assert_eq!(wish(k), Some(Wish::By(STEP)), "{k}"); }
        for k in ["volume_down", "volumedown", "AudioVolumeDown"] { assert_eq!(wish(k), Some(Wish::By(-STEP)), "{k}"); }
        for k in ["mute", "volume_mute", "volumemute", "AudioVolumeMute", "audio_mute"] { assert_eq!(wish(k), Some(Wish::Mute(true)), "{k}"); }
        for k in ["play_pause", "playpause", "media_play_pause", "MediaPlayPause", "play/pause", "VK_MEDIA_PLAY_PAUSE"] { assert_eq!(wish(k), Some(Wish::Key(VK_MEDIA_PLAY_PAUSE, "play and pause")), "{k}"); }
        for k in ["next", "next_track", "media_next_track", "medianext", "MediaTrackNext"] { assert!(matches!(wish(k), Some(Wish::Key(VK_MEDIA_NEXT_TRACK, _))), "{k}"); }
        for k in ["previous", "previous_track", "prevtrack", "media_prev_track", "MediaTrackPrevious"] { assert!(matches!(wish(k), Some(Wish::Key(VK_MEDIA_PREV_TRACK, _))), "{k}"); }
        for (k, n) in [("volume 30", 30), ("volume 30%", 30), ("volume_30", 30), ("volume: 5", 5), ("set volume to 45 percent", 45), ("volume 0", 0), ("volume 400", 100)] { assert_eq!(wish(k), Some(Wish::To(n)), "{k}"); }
        assert_eq!((wish("volume +20"), wish("volume -5")), (Some(Wish::By(20)), Some(Wish::By(-5))));
        assert_eq!((wish("volume"), wish("unmute")), (Some(Wish::Tell), Some(Wish::Mute(false))));
        // Keys for a window stay what they are. Pause is a key of its own, and ctrl with one of these is a shortcut.
        for k in ["", "enter", "ctrl+s", "m", "up", "down", "pause", "pagedown", "space", "f10", "ctrl+volume_up", "alt+next", "volume 12.5", "key", "audio", "media", "win+up"] { assert_eq!(wish(k), None, "{k}"); }
    }
    #[test]
    fn one_call_turns_it_up_and_tells_how_loud_it_is() {
        let mut s = toy(30, false);
        assert_eq!(carry(&mut s, &[Wish::By(STEP)]).unwrap(), format!("The volume of this PC is 40 percent, it was 30, and the sound is on. {HINT}"));
        assert_eq!(carry(&mut s, &[Wish::Tell]).unwrap(), format!("The volume of this PC is 40 percent, and the sound is on. {HINT}"));
        carry(&mut s, &[Wish::To(30)]).unwrap();
        assert_eq!(s.level, 30);
        assert!(carry(&mut s, &[Wish::Mute(true)]).unwrap().contains("30 percent, and the sound is off (muted)"));
        // Asked for twice it stays off, where a key would turn it on again.
        carry(&mut s, &[Wish::Mute(true)]).unwrap();
        assert!(s.off);
        carry(&mut s, &[Wish::By(-STEP)]).unwrap();
        assert!(s.off && s.level == 20, "quieter does not turn the sound on");
        assert!(carry(&mut s, &[Wish::By(STEP)]).unwrap().contains("the sound is on again") && !s.off);
        carry(&mut s, &[Wish::By(-50)]).unwrap();
        assert_eq!(s.level, 0);
    }
    #[test]
    fn louder_means_the_voice_while_it_talks() {
        let up = [Wish::By(STEP)];
        assert!(of_the_voice(&up, true, None).is_some_and(|s| s.contains("talk back volume") && s.contains("volume 14")));
        assert!(of_the_voice(&[Wish::To(30)], true, Some(Duration::from_secs(90))).is_some());
        // Asked again, when nobody talks, and for what has nothing to do with loudness, it goes to Windows.
        assert_eq!(of_the_voice(&up, true, Some(Duration::from_secs(5))), None);
        assert_eq!(of_the_voice(&up, false, None), None);
        assert_eq!(of_the_voice(&[Wish::Mute(true), Wish::Tell], true, None), None);
    }
    #[test]
    fn it_gets_loud_only_with_a_number() {
        let mut s = toy(60, false);
        assert!(carry(&mut s, &vec![Wish::By(STEP); 5]).unwrap().contains("only with a number"));
        assert_eq!(s.level, 80);
        carry(&mut s, &[Wish::By(50)]).unwrap();
        assert_eq!(s.level, 80);
        assert!(!carry(&mut s, &[Wish::To(95)]).unwrap().contains("only with a number"));
        assert_eq!(s.level, 95);
        carry(&mut s, &[Wish::By(STEP)]).unwrap();
        assert_eq!(s.level, 95, "what the user chose is not turned down");
    }
    #[test]
    fn keys_for_music_work_without_speakers_too() {
        let mut s = toy(30, false);
        assert!(carry(&mut s, &[Wish::Key(VK_MEDIA_PLAY_PAUSE, "play and pause")]).unwrap().starts_with("The key for play and pause was pressed. The volume of this PC is 30 percent"));
        s.silent = true;
        assert!(carry(&mut s, &[Wish::Key(VK_MEDIA_NEXT_TRACK, "the next track")]).is_ok());
        assert_eq!((s.keys, s.level), (vec![VK_MEDIA_PLAY_PAUSE, VK_MEDIA_NEXT_TRACK], 30));
        assert!(carry(&mut Toy { level: 0, off: false, keys: vec![], silent: true }, &[Wish::By(STEP)]).is_err());
    }
    /// Reads only. A PC without speakers answers with words.
    #[test]
    fn windows_tells_how_loud_it_is() {
        match Real.now() { Ok((level, _)) => assert!(level <= 100), Err(why) => assert!(why.contains("speakers")) }
    }
}
