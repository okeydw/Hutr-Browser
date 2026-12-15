use super::{Browser, DriverError};
use anyhow::Result;
use serde_json::json;

#[derive(Clone, Copy)]
struct Key<'a> {
    name: &'a str,
    code: &'a str,
    vk: u32,
    modifier: u8,
}

const LEFT_SHIFT: Key<'static> = Key {
    name: "Shift",
    code: "ShiftLeft",
    vk: 16,
    modifier: 8,
};

const MODIFIER_KEYS: [Key<'static>; 4] = [
    LEFT_SHIFT,
    Key {
        name: "Control",
        code: "ControlLeft",
        vk: 17,
        modifier: 2,
    },
    Key {
        name: "Alt",
        code: "AltLeft",
        vk: 18,
        modifier: 1,
    },
    Key {
        name: "Meta",
        code: "MetaLeft",
        vk: 91,
        modifier: 4,
    },
];

enum Stroke {
    Ignore,
    Release,
    Special(Key<'static>),
    Character(char),
}

#[derive(Clone, Copy, PartialEq)]
enum Input {
    Element,
    Actions,
}

impl<'a> Key<'a> {
    fn location(self, input: Input) -> u8 {
        if input == Input::Element {
            return 0;
        }
        if self.modifier != 0 {
            return if self.code.ends_with("Right") { 2 } else { 1 };
        }
        if self.code == "NumpadEnter" {
            return 1;
        }
        if self.code.starts_with("Numpad") {
            return 3;
        }
        0
    }

    fn text(self, mask: u8) -> &'a str {
        if mask & 2 != 0
            || (mask & 5 != 0 && (self.name == "Enter" || self.code.starts_with("Numpad")))
        {
            ""
        } else if self.name == "Enter" {
            "\r"
        } else if self.name.chars().count() == 1 {
            self.name
        } else {
            ""
        }
    }
}

fn stroke(ch: char, input: Input) -> Result<Stroke> {
    let actions = input == Input::Actions;
    let ch = if actions {
        ch
    } else {
        match ch {
            '\u{e007}' => '\u{e006}',
            '\u{e050}' => '\u{e008}',
            '\u{e051}' => '\u{e009}',
            '\u{e052}' => '\u{e00a}',
            '\u{e053}' => '\u{e03d}',
            other => other,
        }
    };
    let (name, code, vk, modifier) = match ch {
        '\u{e000}' => return Ok(Stroke::Release),
        '\u{e001}' => ("Cancel", if actions { "" } else { "Abort" }, 3, 0),
        '\u{e002}' => ("Help", "Help", 47, 0),
        '\u{e005}' => ("Clear", if actions { "" } else { "NumpadClear" }, 12, 0),
        '\u{e00b}' => ("Pause", "Pause", 19, 0),
        '\u{e003}' | '\x08' => ("Backspace", "Backspace", 8, 0),
        '\u{e004}' | '\t' => ("Tab", "Tab", 9, 0),
        '\r' => return Ok(Stroke::Ignore),
        '\u{e006}' | '\n' => ("Enter", "Enter", 13, 0),
        '\u{e007}' => ("Enter", "NumpadEnter", 13, 0),
        '\u{e008}'..='\u{e00a}' => return Ok(Stroke::Special(MODIFIER_KEYS[ch as usize - 0xe008])),
        '\u{e00c}' => ("Escape", "Escape", 27, 0),
        '\u{e00d}' => return Ok(Stroke::Character(' ')),
        '\u{e018}' => return Ok(Stroke::Character(';')),
        '\u{e019}' => return Ok(Stroke::Character('=')),
        '\u{e01a}'..='\u{e023}' => {
            const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
            const CODES: [&str; 10] = [
                "Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6",
                "Numpad7", "Numpad8", "Numpad9",
            ];
            let digit = ch as usize - 0xe01a;
            (DIGITS[digit], CODES[digit], 96 + digit as u32, 0)
        }
        '\u{e024}' => ("*", "NumpadMultiply", 106, 0),
        '\u{e025}' => ("+", "NumpadAdd", 107, 0),
        '\u{e026}' => (",", if actions { "NumpadComma" } else { "Comma" }, 188, 0),
        '\u{e027}' => ("-", "NumpadSubtract", 109, 0),
        '\u{e028}' => (".", "NumpadDecimal", 110, 0),
        '\u{e029}' => ("/", "NumpadDivide", 111, 0),
        '\u{e031}'..='\u{e03c}' => {
            const KEYS: [&str; 12] = [
                "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
            ];
            let index = ch as usize - 0xe031;
            (KEYS[index], KEYS[index], 112 + index as u32, 0)
        }
        '\u{e03d}' => return Ok(Stroke::Special(MODIFIER_KEYS[3])),
        '\u{e040}' => ("ZenkakuHankaku", if actions { "" } else { "Lang5" }, 244, 0),
        '\u{e050}' => ("Shift", "ShiftRight", 161, 8),
        '\u{e051}' => ("Control", "ControlRight", 163, 2),
        '\u{e052}' => ("Alt", "AltRight", 165, 1),
        '\u{e053}' => ("Meta", "MetaRight", 92, 4),
        '\u{e00e}'..='\u{e017}' | '\u{e054}'..='\u{e05d}' => {
            const NAVIGATION: [(&str, &str, u32); 10] = [
                ("PageUp", "Numpad9", 33),
                ("PageDown", "Numpad3", 34),
                ("End", "Numpad1", 35),
                ("Home", "Numpad7", 36),
                ("ArrowLeft", "Numpad4", 37),
                ("ArrowUp", "Numpad8", 38),
                ("ArrowRight", "Numpad6", 39),
                ("ArrowDown", "Numpad2", 40),
                ("Insert", "Numpad0", 45),
                ("Delete", "NumpadDecimal", 46),
            ];
            let keypad = ch >= '\u{e054}';
            let index = ch as usize - if keypad { 0xe054 } else { 0xe00e };
            let (name, code, vk) = NAVIGATION[index];
            (name, if actions && keypad { code } else { name }, vk, 0)
        }
        _ if ('\u{e000}'..='\u{e05d}').contains(&ch) || ch.is_control() => {
            return Err(DriverError::new(
                "unsupported operation",
                "Клавиша Selenium не поддерживается",
            )
            .into());
        }
        _ => return Ok(Stroke::Character(ch)),
    };
    Ok(Stroke::Special(Key {
        name,
        code,
        vk,
        modifier,
    }))
}

pub(super) fn validate_keys(text: &str) -> Result<()> {
    for ch in text.chars() {
        stroke(ch, Input::Element)?;
    }
    Ok(())
}

async fn dispatch(
    browser: &Browser,
    session: &str,
    key: Key<'_>,
    down: bool,
    modifiers: u8,
) -> Result<()> {
    dispatch_key(
        browser,
        session,
        key,
        down,
        modifiers,
        Input::Element,
        false,
    )
    .await
}

async fn dispatch_key(
    browser: &Browser,
    session: &str,
    key: Key<'_>,
    down: bool,
    modifiers: u8,
    input: Input,
    repeat: bool,
) -> Result<()> {
    let text = if down { key.text(modifiers) } else { "" };
    let mut event = json!({
        "type": if !down { "keyUp" } else if text.is_empty() { "rawKeyDown" } else { "keyDown" },
        "key": key.name, "code": key.code, "windowsVirtualKeyCode": key.vk, "modifiers": modifiers, "autoRepeat":repeat
    });
    if down && !text.is_empty() {
        event["text"] = json!(text);
    }
    match key.location(input) {
        3 => event["isKeypad"] = json!(true),
        location => event["location"] = json!(location),
    }
    browser
        .cdp
        .call(Some(session), "Input.dispatchKeyEvent", event)
        .await?;
    Ok(())
}

async fn release(browser: &Browser, session: &str, held: &mut u8) -> Result<()> {
    let mut failure = None;
    for key in MODIFIER_KEYS {
        if *held & key.modifier == 0 {
            continue;
        }
        match dispatch(browser, session, key, false, 0).await {
            Ok(()) => {
                *held &= !key.modifier;
            }
            Err(error) => {
                failure.get_or_insert(error);
            }
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    Ok(())
}

struct Character {
    name: String,
    code: String,
    vk: u32,
    needs_shift: bool,
}

impl Character {
    fn key(&self) -> Key<'_> {
        Key {
            name: &self.name,
            code: &self.code,
            vk: self.vk,
            modifier: 0,
        }
    }
}

fn character(ch: char, shift: bool) -> Character {
    if ch.is_ascii_alphabetic() {
        let upper = ch.to_ascii_uppercase();
        return Character {
            name: (if shift { upper } else { ch }).to_string(),
            code: format!("Key{upper}"),
            vk: upper as u32,
            needs_shift: ch.is_ascii_uppercase(),
        };
    }
    const ROWS: &[(&str, &str, u32)] = &[
        ("0)", "Digit0", 48),
        ("1!", "Digit1", 49),
        ("2@", "Digit2", 50),
        ("3#", "Digit3", 51),
        ("4$", "Digit4", 52),
        ("5%", "Digit5", 53),
        ("6^", "Digit6", 54),
        ("7&", "Digit7", 55),
        ("8*", "Digit8", 56),
        ("9(", "Digit9", 57),
        (";:", "Semicolon", 186),
        ("=+", "Equal", 187),
        (",<", "Comma", 188),
        ("-_", "Minus", 189),
        (".>", "Period", 190),
        ("/?", "Slash", 191),
        ("`~", "Backquote", 192),
        ("[{", "BracketLeft", 219),
        ("\\|", "Backslash", 220),
        ("]}", "BracketRight", 221),
        ("'\"", "Quote", 222),
        ("  ", "Space", 32),
    ];
    for &(pair, code, vk) in ROWS {
        if pair.contains(ch) {
            let value = if shift {
                pair.as_bytes()[1] as char
            } else {
                ch
            };
            return Character {
                name: value.to_string(),
                code: code.to_owned(),
                vk,
                needs_shift: ch != ' ' && pair.ends_with(ch),
            };
        }
    }
    Character {
        name: ch.to_string(),
        code: String::new(),
        vk: 0,
        needs_shift: false,
    }
}

pub(super) fn action_modifier(ch: char) -> Result<u8> {
    match stroke(ch, Input::Actions)? {
        Stroke::Special(key) => Ok(key.modifier),
        Stroke::Character(_) | Stroke::Ignore => Ok(0),
        Stroke::Release => Err(DriverError::new(
            "invalid argument",
            "Используйте сброс действий для отпускания клавиш",
        )
        .into()),
    }
}

pub(super) async fn action_key(
    browser: &Browser,
    session: &str,
    ch: char,
    down: bool,
    mask: u8,
    repeat: bool,
) -> Result<()> {
    let mut mask = mask;
    let literal;
    let key = match stroke(ch, Input::Actions)? {
        Stroke::Ignore => return Ok(()),
        Stroke::Special(key) => key,
        Stroke::Character(ch) => {
            literal = character(ch, mask & 8 != 0);
            if literal.needs_shift {
                mask |= 8;
            }
            literal.key()
        }
        Stroke::Release => {
            return Err(DriverError::new("invalid argument", "Ожидается клавиша").into())
        }
    };
    dispatch_key(browser, session, key, down, mask, Input::Actions, repeat).await
}

pub(super) async fn send_keys(
    browser: &Browser,
    session: &str,
    text: &str,
    mut held: u8,
) -> Result<()> {
    validate_keys(text)?;
    let result: Result<()> = async {
        for ch in text.chars() {
            let mut mask = held;
            let mut temporary_shift = false;
            let literal;
            let key = match stroke(ch, Input::Element)? {
                Stroke::Ignore => continue,
                Stroke::Release => {
                    release(browser, session, &mut held).await?;
                    continue;
                }
                Stroke::Special(key) if key.modifier != 0 => {
                    if held & key.modifier != 0 {
                        dispatch(browser, session, key, false, mask & !key.modifier).await?;
                        held &= !key.modifier;
                    } else {
                        held |= key.modifier;
                        dispatch(browser, session, key, true, mask | key.modifier).await?;
                    }
                    continue;
                }
                Stroke::Special(key) => key,
                Stroke::Character(ch) => {
                    literal = character(ch, mask & 8 != 0);
                    if literal.needs_shift && mask & 8 == 0 {
                        held |= LEFT_SHIFT.modifier;
                        dispatch(browser, session, LEFT_SHIFT, true, mask).await?;
                        temporary_shift = true;
                        mask |= 8;
                    }
                    literal.key()
                }
            };
            let pressed = dispatch(browser, session, key, true, mask).await;
            let lifted = dispatch(browser, session, key, false, mask).await;
            if temporary_shift {
                dispatch(browser, session, LEFT_SHIFT, false, mask & !8).await?;
                held &= !LEFT_SHIFT.modifier;
            }
            pressed?;
            lifted?;
        }
        Ok(())
    }
    .await;
    let released = release(browser, session, &mut held).await;
    result.and(released)
}
