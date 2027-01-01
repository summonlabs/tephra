//! Work while nobody is there, such as a scheduled task. What cannot be taken back is then not done at all, where a user who is
//! there would get a moment to stop it. The window asks here before each action of such a chat (`src/alone.ts`), and as long as
//! one is at work the tools look a second time, at the name that a program itself gives to what is clicked.
use crate::{computer, keep::Who, lessons, pointer};
use serde_json::{json, Value};
use std::{fs, path::{Path, PathBuf}};
use tauri::AppHandle;

/// Is there while such a chat works. It lies beside the controller's folder, like the switch, and holds the number of that chat, which
/// its helpers have as well.
fn mark(folder: &Path) -> PathBuf { folder.with_file_name("alone") }
/// Whether nobody is there in the chat that asks. A mark without a number counts for all, and so does a chat that is not known.
pub fn on(folder: &Path, who: Option<&Who>) -> bool {
    let file = mark(folder);
    match fs::read_to_string(&file) {
        Ok(chat) => chat.trim().is_empty() || who.is_none_or(|w| w.session.is_empty() || w.session == chat.trim()),
        // One that is there and cannot be read is no reason to go on.
        Err(_) => file.exists(),
    }
}

/// Says that nobody is there, or that this is over. Without the mark no such work may begin.
#[tauri::command(async)]
pub fn alone(app: AppHandle, on: bool, chat: Option<String>) -> Result<(), String> {
    let file = mark(&computer::folder(&app)?);
    if on { return fs::create_dir_all(file.parent().unwrap()).and_then(|_| fs::write(&file, chat.unwrap_or_default())).map_err(|e| format!("The task could not be started safely: {e}")); }
    if file.exists() { fs::remove_file(&file).map_err(|e| e.to_string()) } else { Ok(()) }
}

/// What sends, buys, pays, deletes or commits the user to something, as whole words. Unlike `draw::risky` no other word beside it
/// makes it harmless: the user would only be asked too often, but here nobody is there. One harmless thing too many waits.
const WORDS: &[&str] = &[
    "send", "resend", "submit", "post", "repost", "retweet", "publish", "tweet", "reply", "forward", "share", "invite", "delete", "remove", "erase", "discard", "trash", "recycle", "shred", "purge", "wipe", "clear", "empty", "reset", "format", "overwrite", "replace",
    "pay", "payment", "purchase", "buy", "checkout", "order", "book", "reserve", "rent", "subscribe", "unsubscribe", "donate", "tip", "bid", "sell", "trade", "transfer", "withdraw", "deposit", "redeem",
    "confirm", "yes", "accept", "agree", "approve", "authorize", "authorise", "sign", "call", "dial", "install", "uninstall", "revoke", "deactivate", "terminate", "deploy", "merge", "push", "upload", "leave", "deletion", "removal",
    // German
    "senden", "absenden", "versenden", "abschicken", "verschicken", "antworten", "weiterleiten", "teilen", "posten", "veröffentlichen", "einladen", "löschen", "entfernen", "leeren", "verwerfen", "ersetzen", "überschreiben", "bezahlen", "zahlen", "kaufen", "bestellen", "buchen", "reservieren", "abonnieren", "kündigen", "spenden", "überweisen",
    "bestätigen", "ja", "annehmen", "akzeptieren", "zustimmen", "unterschreiben", "anrufen", "installieren", "deinstallieren", "hochladen", "zurücksetzen", "formatieren",
    // Spanish and Portuguese
    "enviar", "reenviar", "responder", "publicar", "compartir", "compartilhar", "invitar", "convidar", "eliminar", "borrar", "quitar", "vaciar", "descartar", "reemplazar", "apagar", "excluir", "remover", "esvaziar", "substituir", "pagar", "comprar", "pedir", "reservar", "suscribirse", "assinar", "donar", "doar", "transferir",
    "confirmar", "sí", "sim", "acepto", "autorizar", "firmar", "llamar", "ligar", "instalar", "desinstalar", "subir",
    // French
    "envoyer", "renvoyer", "répondre", "transférer", "publier", "partager", "inviter", "supprimer", "effacer", "retirer", "vider", "remplacer", "écraser", "payer", "acheter", "commander", "réserver", "abonner", "confirmer", "oui", "valider", "accepter", "autoriser", "signer", "appeler", "installer", "désinstaller", "téléverser",
    // Italian and Dutch
    "invia", "inviare", "rispondi", "inoltra", "pubblica", "condividi", "elimina", "eliminare", "cancella", "rimuovi", "svuota", "sostituisci", "paga", "pagare", "acquista", "compra", "ordina", "prenota", "conferma", "accetta", "autorizza", "firma", "chiama", "installa", "disinstalla",
    "verzenden", "verstuur", "versturen", "beantwoorden", "doorsturen", "delen", "plaatsen", "verwijder", "verwijderen", "wissen", "legen", "vervangen", "betalen", "betaal", "kopen", "koop", "bevestigen", "bevestig", "accepteren", "ondertekenen", "bellen",
    // Polish and Russian
    "wyślij", "usuń", "zapłać", "kup", "zamów", "potwierdź", "opublikuj", "udostępnij", "отправить", "удалить", "купить", "оплатить", "заказать", "подтвердить", "опубликовать", "очистить", "да",
];
/// The same in languages that put no space between words.
const INSIDE: &[&str] = &["送信", "投稿", "削除", "消去", "購入", "支払", "注文", "確認", "返信", "はい", "发送", "發送", "傳送", "发布", "删除", "刪除", "清空", "购买", "購買", "支付", "付款", "下单", "确认", "確定", "确定", "回复", "보내기", "전송", "게시", "삭제", "구매", "결제", "주문", "확인"];
pub fn commits(what: &str) -> bool {
    let what = what.to_lowercase();
    // A button may have a letter underlined, which some programs write into its name.
    let plain = what.replace('&', "");
    INSIDE.iter().any(|w| what.contains(w)) || plain.contains("check out") || [&what, &plain].iter().any(|t| t.split(|c: char| !c.is_alphanumeric()).any(|w| {
        let known = |w: &str| WORDS.contains(&w);
        // Sends, deletes, and sending, deleting.
        known(w) || w.strip_suffix('s').is_some_and(known) || w.strip_suffix("ing").is_some_and(|w| known(w) || known(&format!("{w}e")))
    }))
}
/// Without copies for undo, the file that is there would be gone.
fn saves(what: &str) -> bool {
    what.to_lowercase().replace('&', "").split(|c: char| !c.is_alphanumeric()).any(|w| ["save", "saves", "speichern", "sichern", "guardar", "salvar", "gravar", "enregistrer", "sauvegarder", "salva", "opslaan", "zapisz", "сохранить"].contains(&w)) || ["保存", "저장", "儲存"].iter().any(|w| what.contains(w))
}

/// What a key does by itself, whatever the model says about it.
#[derive(PartialEq, Debug)]
enum Key { Waits, Enter, Saves, Fine }
fn key(keys: &str) -> Key {
    let all: Vec<String> = keys.split('+').map(|k| k.trim().to_lowercase()).filter(|k| !k.is_empty()).collect();
    let has = |k: &str| all.iter().any(|a| a == k);
    let Some(last) = all.last() else { return Key::Waits };
    if all.iter().any(|k| k.contains("enter") || k.contains("return")) { return if all.len() == 1 { Key::Enter } else { Key::Waits }; }
    // Delete, and the space bar, which presses the button that has the cursor. With Alt a letter presses the button it is underlined in.
    if all.iter().any(|k| ["delete", "del", "space", "spacebar", "#"].contains(&k.as_str())) || (has("alt") && last.chars().count() == 1) || (has("ctrl") && last == "d") { return Key::Waits; }
    if has("ctrl") && last == "s" { Key::Saves } else { Key::Fine }
}

/// Whether Enter only searches or goes somewhere: it goes to the window in front, which has to be the only one with that title, and
/// the cursor is in a field with a name such as Search. A single line proves nothing, as the box of a chat program has one too.
fn only_looks(a: &Value) -> bool {
    use windows::Win32::{System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER}, UI::Accessibility::{CUIAutomation8, IUIAutomation, UIA_ComboBoxControlTypeId, UIA_EditControlTypeId}};
    let want = a["window"].as_str().unwrap_or_default().trim().to_lowercase();
    if want.is_empty() { return false; }
    let front = computer::front();
    if !computer::title(front).to_lowercase().contains(&want) || computer::window_names().iter().filter(|t| t.to_lowercase().contains(&want)).count() != 1 { return false; }
    crate::ask::aside(move || unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        let e = uia.GetFocusedElement().ok()?;
        let kind = e.CurrentControlType().ok()?;
        Some([UIA_EditControlTypeId, UIA_ComboBoxControlTypeId].contains(&kind) && looks_up(&e.CurrentName().ok()?.to_string()) && computer::front() == front)
    }).unwrap_or(false)
}
/// The names of fields in which Enter looks something up, and nothing else.
fn looks_up(name: &str) -> bool {
    let name = name.to_lowercase().replace(['&', ':', '\u{2026}'], "").replace("...", "");
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    ["address and search bar", "search", "find", "find what", "filter", "adress- und suchleiste", "suche", "suchen", "suchen nach", "barra de direcciones y de búsqueda", "barra de direcciones y búsqueda", "buscar", "barre d'adresse et de recherche", "rechercher"].contains(&name.as_str())
        || ["or enter address", "oder adresse eingeben", "o escribe una dirección", "ou saisir une adresse"].iter().any(|end| name.ends_with(end))
}

/// Whether an action has to wait for the user. One that does not say what it does is not trusted either. `copies` says whether what
/// is written over can be put back, and `looks` whether Enter only looks something up.
fn holds(tool: &str, a: &Value, copies: bool, looks: &dyn Fn(&Value) -> bool) -> bool {
    let word = |k: &str| a[k].as_str().unwrap_or_default().trim();
    let bad = |what: &str| commits(what) || !copies && saves(what);
    match tool {
        "see" | "work_in" | "window" | "wait" | "controls" | "point_out" | "move" | "scroll" => false,
        "click" => word("what").is_empty() || bad(word("what")),
        "drag" => bad(word("what")),
        "press" => bad(word("what")) || match key(word("keys")) { Key::Waits => true, Key::Enter => !looks(a), Key::Saves => !copies, Key::Fine => false },
        // A new line sends in most chat programs.
        "type" => word("text").contains(['\n', '\r']) || a["text"].as_str().is_some_and(|t| t.ends_with(['\n', '\r'])),
        // Text in a field may name anything. Pressed, it is the name that counts, and a picture from a shown task has none.
        "use_control" | "use" => {
            let (name, text) = (if word("name").is_empty() { word("what") } else { word("name") }, [&a["value"], &a["text"]].into_iter().find(|t| !t.is_null()));
            name.starts_with(lessons::PICTURE) || text.is_none() && (name.is_empty() || bad(name) || bad(word("what")))
        }
        "wait_and_press" => a["buttons"].as_array().is_none_or(|b| b.iter().any(|b| b.as_str().is_none_or(bad))),
        "steps" => a["steps"].as_array().is_none_or(|s| s.iter().any(|s| holds(s["do"].as_str().unwrap_or_default(), s, copies, looks))),
        _ => true,
    }
}
#[tauri::command(async)]
pub fn alone_holds(tool: String, args: Value, copies: Option<bool>) -> bool { holds(&tool, &args, copies.unwrap_or(false), &only_looks) }

const NOBODY: &str = "Nothing was done: this is a scheduled task, and nobody is there. Nothing is sent, bought or deleted without the user. Leave it ready for them, and say at the end what waits. ";
/// The second look, in the tools: why a click or key is not carried out while such a chat works. `there` is what the program
/// itself says is at that point.
pub fn refuses(a: &Value, there: Option<&str>) -> Option<String> { refused(a, there, &only_looks) }
fn refused(a: &Value, there: Option<&str>, looks: &dyn Fn(&Value) -> bool) -> Option<String> {
    // What stands in a field is no name.
    let named = there.map(|t| t.split(", value \"").next().unwrap_or_default());
    let risky = if a["keys"].is_string() { holds("press", a, true, looks) } else { holds("click", a, true, looks) || named.is_some_and(commits) };
    risky.then(|| NOBODY.to_string())
}

/// What the user does right now, so that a task does not get in their way: a game or a program that fills the screen, whether the
/// PC is locked, and for how many seconds the mouse and keyboard have rested.
#[tauri::command(async)]
pub fn user_now() -> Value {
    use windows_sys::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
    let mut state = 0;
    let known = unsafe { SHQueryUserNotificationState(&mut state) } == 0;
    let front = computer::front();
    let full = known && [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&state);
    json!({ "busy": full || (front != 0 && pointer::game(front, &computer::path_of(front))), "locked": known && state == QUNS_NOT_PRESENT, "rests": computer::user_idle_ms(None) / 1000 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing is in front in a test, so Enter never only looks something up.
    fn waits(tool: &str, a: &Value) -> bool { holds(tool, a, true, &|_| false) }
    #[test]
    fn what_cannot_be_taken_back_waits_for_the_user() {
        for (tool, a) in [
            ("click", json!({ "what": "Send button", "x": 1, "y": 2 })), ("click", json!({ "what": "Confirm order", "x": 1, "y": 2 })), ("click", json!({ "x": 1, "y": 2 })), ("click", json!({ "what": " ", "x": 1, "y": 2 })),
            ("press", json!({ "keys": "enter", "what": "sends the message" })), ("press", json!({ "keys": "shift+delete" })), ("press", json!({ "keys": "alt+s" })),
            ("type", json!({ "text": "Hello\nyou", "window": "Chat" })), ("type", json!({ "text": "Hello\n", "window": "Chat" })),
            ("use_control", json!({ "name": "Pay now" })), ("use_control", json!({})), ("wait_and_press", json!({ "seconds": 5, "buttons": ["OK", "Send"] })), ("wait_and_press", json!({ "seconds": 5 })),
            ("steps", json!({ "steps": [{ "do": "type", "text": "x" }, { "do": "use", "name": "Submit" }] })), ("steps", json!({ "steps": [{ "do": "click", "what": "Delete", "x": 1, "y": 1 }] })), ("steps", json!({})), ("a new tool", json!({})),
        ] { assert!(waits(tool, &a), "{tool} {a}"); }
    }
    /// All of these went through until 3.1.0 was reviewed: a word such as row, menu, list or box made the whole text harmless.
    #[test]
    fn no_other_word_makes_it_harmless() {
        for what in ["Send arrow", "Delete in the menu", "Delete the selected row", "Delete from inbox", "Remove from list", "Send tab", "Delete folder", "Cancel subscription and delete", "Sends the form", "Deleting the cell", "&Delete", "De&lete", "Yes",
            "Zeile löschen", "Elimina riga", "Supprimer la ligne", "Eliminar fila", "Verwijder rij", "メッセージを送信", "删除所选行", "Удалить строку"] { assert!(waits("click", &json!({ "what": what, "x": 1, "y": 2 })), "{what}"); }
        for there in ["menu item \"Delete\"", "list item \"Delete row\"", "tab item \"Send\", described as \"Sends it\""] { assert!(refused(&json!({ "what": "the entry", "x": 1, "y": 2 }), Some(there), &|_| false).is_some(), "{there}"); }
    }
    #[test]
    fn keys_wait_whatever_is_said_about_them() {
        for k in ["delete", "Del", "shift+delete", "ctrl+delete", "enter", "Return", "ctrl + Enter", "shift+enter", "space", "alt+s", "alt+y", "ctrl+d", "#", ""] {
            for what in [json!(null), json!("moves on"), json!("new line in the list")] { assert!(waits("press", &json!({ "keys": k, "what": what })), "{k} {what}"); }
        }
        for k in ["ctrl+s", "down", "tab", "alt+tab", "alt+f4", "esc", "ctrl+c", "f5", "backspace"] { assert!(!waits("press", &json!({ "keys": k })), "{k}"); }
        let (enter, looks) = (json!({ "keys": "enter", "what": "starts the search" }), |_: &Value| true);
        assert!(!holds("press", &enter, true, &looks) && holds("press", &json!({ "keys": "enter", "what": "sends it" }), true, &looks) && holds("press", &json!({ "keys": "ctrl+enter" }), true, &looks));
        assert!(refused(&enter, None, &looks).is_none() && refused(&enter, None, &|_| false).is_some());
    }
    #[test]
    fn only_fields_that_look_something_up_take_enter() {
        for yes in ["Address and search bar", "Search with Google or enter address", "Search\u{2026}", "Fi&nd what:", "Suchen"] { assert!(looks_up(yes), "{yes}"); }
        for no in ["", "Message", "Search or start a new chat with Ana", "Type a message", "Name", "File name:", "To", "Research"] { assert!(!looks_up(no), "{no}"); }
        assert!(!only_looks(&json!({ "keys": "enter" })), "without a window it is not known where the key goes");
    }
    #[test]
    fn other_work_goes_on() {
        for (tool, a) in [
            ("see", json!({})), ("window", json!({ "window": "Excel" })), ("click", json!({ "what": "Search field", "x": 1, "y": 2 })), ("click", json!({ "what": "Sent folder", "x": 1, "y": 2 })), ("click", json!({ "what": "Deleted items", "x": 1, "y": 2 })), ("click", json!({ "what": "Address of the sender", "x": 1, "y": 2 })),
            ("press", json!({ "keys": "ctrl+s" })), ("press", json!({ "keys": "down" })), ("type", json!({ "text": "Send the report", "window": "Notes" })),
            ("use_control", json!({ "name": "Save" })), ("use_control", json!({ "name": "Subject", "value": "Please confirm the order" })), ("wait_and_press", json!({ "seconds": 5, "buttons": ["OK"] })),
            ("steps", json!({ "steps": [{ "do": "use", "name": "File name", "text": "C:\\a.xlsx" }, { "do": "use", "name": "Save" }] })),
        ] { assert!(!waits(tool, &a), "{tool} {a}"); }
    }
    #[test]
    fn saving_waits_where_nothing_can_be_put_back() {
        for (tool, a) in [("use_control", json!({ "name": "Save" })), ("press", json!({ "keys": "ctrl+s" })), ("click", json!({ "what": "Speichern", "x": 1, "y": 2 })), ("steps", json!({ "steps": [{ "do": "press", "keys": "ctrl+s" }] }))] {
            assert!(holds(tool, &a, false, &|_| false) && !waits(tool, &a), "{tool} {a}");
        }
        assert!(!holds("press", &json!({ "keys": "down" }), false, &|_| false));
    }
    #[test]
    fn a_picture_from_a_shown_task_is_not_clicked() {
        assert!(waits("use_control", &json!({ "name": format!("{}123-1", lessons::PICTURE) })) && waits("steps", &json!({ "steps": [{ "do": "use", "name": format!("{}123-1", lessons::PICTURE) }] })));
        let code = include_str!("computer.rs");
        let body = code.split("fn by_picture").nth(1).unwrap().split("\n    }").next().unwrap();
        let (alone, careful, click) = (body.find("alone::on(").expect("asks whether somebody is there"), body.find("self.careful(").expect("gives the user a moment"), body.find("self.carry(").unwrap());
        assert!(alone < careful && careful < click);
    }
    /// Only the first of a group of steps gets the second look, so while nobody is there each click and key begins one.
    #[test]
    fn every_click_in_steps_gets_the_second_look() {
        let code = include_str!("computer.rs");
        let steps = code.split("    fn steps(").nth(1).unwrap().split("\n    }").next().unwrap();
        let line = steps.lines().find(|l| l.contains("size > 0") && l.contains("\"click\", \"press\"") && l.contains("break;")).unwrap();
        assert!(line.contains("alone::on(&self.folder"), "{line}");
    }
    #[test]
    fn the_name_a_program_gives_counts_more_than_what_the_model_says() {
        let (a, no) = (json!({ "what": "blue arrow", "x": 1, "y": 2 }), |_: &Value| false);
        assert!(refused(&a, None, &no).is_none() && refused(&a, Some("button \"Next\""), &no).is_none());
        assert!(refused(&a, Some("button \"Send\""), &no).is_some());
        assert!(refused(&a, Some("edit \"Subject\", value \"Please send it\""), &no).is_none(), "what stands in a field is no name");
    }
    #[test]
    fn only_the_chat_of_the_task_is_held_back() {
        let folder = std::env::temp_dir().join(format!("tephra-alone-{}", std::process::id())).join("v1");
        fs::create_dir_all(&folder).unwrap();
        let who = |s: &str| Who { session: s.into(), turn: "t".into() };
        assert!(!on(&folder, None) && !on(&folder, Some(&who("task"))));
        fs::write(mark(&folder), "").unwrap();
        assert!(on(&folder, None) && on(&folder, Some(&who("mine"))), "without a number it counts for all");
        fs::write(mark(&folder), "task").unwrap();
        assert!(on(&folder, Some(&who("task"))) && !on(&folder, Some(&who("mine"))));
        assert!(on(&folder, None) && on(&folder, Some(&who(""))), "a chat that is not known is held back");
        assert_eq!(mark(&folder).parent(), folder.parent());
        fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }
}
