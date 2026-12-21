use super::{webdriver_keys, DriverError, Result, Value};
use std::collections::{HashMap, HashSet};

const ELEMENT: &str = "element-6066-11e4-a52e-4f735466cecf";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Kind {
    Keyboard,
    Mouse,
    Pen,
    Touch(u8),
    Wheel,
    None,
}

pub(super) enum Origin {
    Viewport,
    Pointer,
    Element(String),
}

pub(super) struct Target {
    pub origin: Origin,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    Key(char, u8),
    Button(Kind, usize),
}

pub(super) enum Action {
    Press(Press, bool, Properties),
    Move(Kind, Target, u64, Properties),
    CancelTouch(Kind),
    Scroll(Target, i32, i32, u64),
}

#[derive(Default)]
pub(super) struct Tick {
    pub actions: Vec<Action>,
    pub duration: u64,
}

pub(super) struct Plan {
    pub ticks: Vec<Tick>,
    pub sources: HashMap<String, Kind>,
}

fn invalid(message: &str) -> anyhow::Error {
    DriverError::new("invalid argument", message).into()
}

fn unsupported(message: &str) -> anyhow::Error {
    DriverError::new("unsupported operation", message).into()
}

fn integer(item: &Value, name: &str) -> Result<i32> {
    item[name]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| invalid("Координаты и смещения должны быть целыми числами"))
}

#[derive(Clone, Copy, Default)]
pub(super) struct Properties {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub pressure: Option<f64>,
    pub tangential: f64,
    pub tilt_x: i32,
    pub tilt_y: i32,
    pub twist: i32,
}

fn properties(item: &Value) -> Result<Properties> {
    let number = |name: &str, low: f64, high: f64| {
        item.get(name)
            .map(|value| {
                value
                    .as_f64()
                    .filter(|v| (low..=high).contains(v))
                    .ok_or_else(|| invalid(&format!("Неверное значение {name}")))
            })
            .transpose()
    };
    let angle = |name: &str, low: i32, high: i32| {
        if item.get(name).is_none() {
            return Ok(0);
        }
        let value = integer(item, name)?;
        if !(low..=high).contains(&value) {
            return Err(invalid(&format!("Неверное значение {name}")));
        }
        Ok(value)
    };
    Ok(Properties {
        width: number("width", 0., f32::MAX as f64)?,
        height: number("height", 0., f32::MAX as f64)?,
        pressure: number("pressure", 0., 1.)?,
        tangential: number("tangentialPressure", -1., 1.)?.unwrap_or_default(),
        tilt_x: angle("tiltX", -90, 90)?,
        tilt_y: angle("tiltY", -90, 90)?,
        twist: angle("twist", 0, 359)?,
    })
}

fn target(item: &Value, wheel: bool) -> Result<Target> {
    let origin = match item.get("origin") {
        None => Origin::Viewport,
        Some(v) if v == "viewport" => Origin::Viewport,
        Some(v) if v == "pointer" && !wheel => Origin::Pointer,
        Some(v) if v.is_object() => Origin::Element(
            v[ELEMENT]
                .as_str()
                .ok_or_else(|| invalid("Нужна ссылка на элемент"))?
                .to_owned(),
        ),
        _ => return Err(invalid("Неверная точка отсчёта для действия")),
    };
    Ok(Target {
        origin,
        x: integer(item, "x")?,
        y: integer(item, "y")?,
    })
}

fn push_step(tick: &mut Tick, kind: Kind, item: &Value) -> Result<()> {
    let op = item["type"]
        .as_str()
        .ok_or_else(|| invalid("Не указан тип действия"))?;
    let duration = match item.get("duration") {
        None => 0,
        Some(v) => v
            .as_u64()
            .filter(|ms| *ms <= 60000)
            .ok_or_else(|| invalid("Длительность действия должна быть от 0 до 60000 мс"))?,
    };
    if matches!(op, "pause" | "pointerMove" | "scroll") {
        tick.duration = tick.duration.max(duration);
    }
    tick.actions.push(match (kind, op) {
        (_, "pause") => return Ok(()),
        (Kind::Keyboard, "keyDown" | "keyUp") => {
            let mut chars = item["value"].as_str().unwrap_or_default().chars();
            let ch = chars
                .next()
                .filter(|_| chars.next().is_none())
                .ok_or_else(|| invalid("Для нажатия требуется один символ"))?;
            Action::Press(
                Press::Key(ch, webdriver_keys::action_modifier(ch)?),
                op == "keyDown",
                Properties::default(),
            )
        }
        (Kind::Mouse | Kind::Pen | Kind::Touch(_), "pointerDown" | "pointerUp") => {
            let button = item["button"]
                .as_u64()
                .filter(|b| *b <= 4)
                .ok_or_else(|| invalid("Кнопка указателя должна быть от 0 до 4"))?;
            if matches!(kind, Kind::Touch(_)) && button != 0 {
                return Err(invalid("Для касания укажите кнопку 0"));
            }
            Action::Press(
                Press::Button(kind, button as usize),
                op == "pointerDown",
                properties(item)?,
            )
        }
        (Kind::Mouse | Kind::Pen | Kind::Touch(_), "pointerMove") => {
            Action::Move(kind, target(item, false)?, duration, properties(item)?)
        }
        (Kind::Wheel, "scroll") => Action::Scroll(
            target(item, true)?,
            integer(item, "deltaX")?,
            integer(item, "deltaY")?,
            duration,
        ),
        (Kind::Touch(_), "pointerCancel") => Action::CancelTouch(kind),
        (Kind::Mouse | Kind::Pen, "pointerCancel") => {
            return Err(unsupported(
                "Для сброса действий используйте DELETE /actions",
            ))
        }
        _ => return Err(invalid("Действие не соответствует типу устройства ввода")),
    });
    Ok(())
}

pub(super) fn parse(body: &Value, known: &HashMap<String, Kind>) -> Result<Plan> {
    let sequences = body["actions"]
        .as_array()
        .ok_or_else(|| invalid("Ожидается массив actions"))?;
    let mut ids = HashSet::new();
    let mut sources = known.clone();
    let mut ticks: Vec<Tick> = Vec::new();
    let mut count = 0;
    for sequence in sequences {
        let id = sequence["id"]
            .as_str()
            .filter(|id| id.len() <= 256)
            .ok_or_else(|| invalid("Нужен строковый идентификатор устройства до 256 байт"))?;
        if !ids.insert(id) {
            return Err(invalid("Повторяется идентификатор устройства"));
        }
        let kind = match sequence["type"].as_str() {
            Some("pointer") => {
                if sequence.get("parameters").is_some_and(|p| !p.is_object()) {
                    return Err(invalid("Ожидается объект parameters"));
                }
                match sequence["parameters"].get("pointerType") {
                    None => Kind::Mouse,
                    Some(v) if v == "mouse" => Kind::Mouse,
                    Some(v) if v == "pen" => Kind::Pen,
                    Some(v) if v == "touch" => {
                        if let Some(Kind::Touch(index)) = sources.get(id) {
                            Kind::Touch(*index)
                        } else {
                            let index = sources
                                .values()
                                .filter(|kind| matches!(kind, Kind::Touch(_)))
                                .count();
                            if index >= 10 {
                                return Err(unsupported(
                                    "Поддерживается до десяти одновременных касаний",
                                ));
                            }
                            Kind::Touch(index as u8)
                        }
                    }
                    _ => return Err(invalid("Неизвестный тип указателя")),
                }
            }
            Some("key") => Kind::Keyboard,
            Some("wheel") => Kind::Wheel,
            Some("none") => Kind::None,
            _ => return Err(invalid("Неизвестный источник действий")),
        };
        if let Some(previous) = sources.get(id) {
            if *previous != kind {
                return Err(invalid("Идентификатор уже принадлежит другому устройству"));
            }
        } else {
            if sources.len() >= 32 {
                return Err(invalid("Слишком много устройств ввода"));
            }
            if kind != Kind::None && sources.values().any(|v| *v == kind) {
                return Err(unsupported(
                    "Перед сменой устройства ввода выполните reset_actions()",
                ));
            }
            sources.insert(id.to_owned(), kind);
        }
        let steps = sequence["actions"]
            .as_array()
            .ok_or_else(|| invalid("Ожидается массив действий устройства"))?;
        count += steps.len();
        if count > 8192 {
            return Err(invalid("Цепочка превышает 8192 действия"));
        }
        for (index, step) in steps.iter().enumerate() {
            if ticks.len() == index {
                ticks.push(Tick::default());
            }
            push_step(&mut ticks[index], kind, step)?;
        }
    }
    if ticks.iter().map(|tick| tick.duration).sum::<u64>() > 60000 {
        return Err(invalid("Суммарная длительность шагов превышает 60 секунд"));
    }
    Ok(Plan { ticks, sources })
}
