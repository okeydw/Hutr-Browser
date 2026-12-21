use super::*;

fn navigation(key: Key) -> Option<(&'static str, u8)> {
    Some(match key {
        Key::Enter => ("Enter", 13),
        Key::Backspace => ("Backspace", 8),
        Key::Tab => ("Tab", 9),
        Key::Escape => ("Escape", 27),
        Key::Delete => ("Delete", 46),
        Key::ArrowLeft => ("ArrowLeft", 37),
        Key::ArrowUp => ("ArrowUp", 38),
        Key::ArrowRight => ("ArrowRight", 39),
        Key::ArrowDown => ("ArrowDown", 40),
        Key::Home => ("Home", 36),
        Key::End => ("End", 35),
        Key::PageUp => ("PageUp", 33),
        Key::PageDown => ("PageDown", 34),
        _ => return None,
    })
}

impl View {
    pub(super) fn events(&mut self, i: &InputState, rect: Rect, scale: f32) {
        let map = |p: Pos2| ((rect.clamp(p) - rect.min) / scale).to_pos2();
        if !i.focused {
            self.typing = false;
            if let Some(p) = self.down.take() {
                self.input.push(Input::Button(p.x, p.y, false));
            }
            return;
        }
        for e in &i.events {
            if self.input.len() >= 128 && !matches!(e, Event::PointerButton { pressed: false, .. })
            {
                continue;
            }
            match e {
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    ..
                } => {
                    if *pressed {
                        self.typing = rect.contains(*pos);
                    }
                    if (*pressed && self.typing) || (!pressed && self.down.is_some()) {
                        let p = map(*pos);
                        self.down = pressed.then_some(p);
                        self.input.push(Input::Button(p.x, p.y, *pressed));
                    }
                }
                Event::PointerMoved(pos) if rect.contains(*pos) || self.down.is_some() => {
                    let p = map(*pos);
                    if let Some(last) = &mut self.down {
                        *last = p;
                    }
                    if matches!(self.input.last(), Some(Input::Move(..))) {
                        self.input.pop();
                    }
                    self.input.push(Input::Move(p.x, p.y, self.down.is_some()));
                }
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                } if !modifiers.command && !modifiers.ctrl => {
                    if let Some(pos) = i.pointer.hover_pos().filter(|p| rect.contains(*p)) {
                        let p = map(pos);
                        let amount = match unit {
                            MouseWheelUnit::Point => 1. / scale,
                            MouseWheelUnit::Line => 40.,
                            MouseWheelUnit::Page => rect.height() / scale,
                        };
                        self.input.push(Input::Wheel(
                            p.x,
                            p.y,
                            -delta.x * amount,
                            -delta.y * amount,
                        ));
                    }
                }
                Event::Text(text) if self.typing && text.len() <= 4096 => {
                    if let Some(Input::Text(last)) = self
                        .input
                        .last_mut()
                        .filter(|s| matches!(s,Input::Text(v) if v.len()+text.len()<=4096))
                    {
                        last.push_str(text);
                    } else {
                        self.input.push(Input::Text(text.clone()));
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if self.typing && !modifiers.command && !modifiers.ctrl && !modifiers.alt => {
                    if let Some((name, code)) = navigation(*key) {
                        self.input.push(Input::Key(name, code, modifiers.shift));
                    }
                }
                _ => {}
            }
        }
    }
}
