use super::*;

impl View {
    pub(super) fn tab_bar(&mut self, ui: &mut Ui, p: Palette, readonly: bool) {
        if self.tabs.is_empty() {
            return;
        }
        let width = (ui.available_width() / self.tabs.len() as f32 - 6.).clamp(150., 236.);
        let interactive = !readonly && !self.changing;
        let mut action = if interactive {
            ui.input(|input| {
                if !input.focused {
                    return None;
                }
                let index = self
                    .tabs
                    .iter()
                    .position(|tab| Some(&tab.id) == self.target.as_ref())?;
                input.events.iter().find_map(|event| {
                    let Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } = event
                    else {
                        return None;
                    };
                    if !modifiers.ctrl || modifiers.alt {
                        return None;
                    }
                    match key {
                        Key::Tab if self.tabs.len() > 1 => {
                            let delta = if modifiers.shift {
                                self.tabs.len() - 1
                            } else {
                                1
                            };
                            Some(Action::Select(
                                self.tabs[(index + delta) % self.tabs.len()].id.clone(),
                            ))
                        }
                        Key::W if !modifiers.shift => {
                            Some(Action::Close(self.tabs[index].id.clone()))
                        }
                        _ => None,
                    }
                })
            })
        } else {
            None
        };
        let reveal = std::mem::take(&mut self.reveal);
        ScrollArea::horizontal()
            .id_salt(("tab-strip", ui.ctx().viewport_id()))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 5.;
                ui.horizontal(|ui| {
                    for (n, tab) in self.tabs.iter().enumerate() {
                        let active = self.target.as_ref() == Some(&tab.id);
                        let title = if tab.title.is_empty() {
                            format!("Вкладка {}", n + 1)
                        } else {
                            tab.title.clone()
                        };
                        let (rect, response) = ui
                            .push_id(&tab.id, |ui| {
                                ui.allocate_exact_size(
                                    vec2(width, 35.),
                                    if interactive {
                                        Sense::click()
                                    } else {
                                        Sense::hover()
                                    },
                                )
                            })
                            .inner;
                        let split = rect.right() - if readonly { 0. } else { 30. };
                        let mut body = rect;
                        body.max.x = split;
                        let close = Rect::from_center_size(
                            pos2(split + 13., rect.center().y),
                            Vec2::splat(25.),
                        );
                        let over_close =
                            !readonly && response.hover_pos().is_some_and(|p| close.contains(p));
                        response.widget_info(|| {
                            WidgetInfo::selected(
                                WidgetType::SelectableLabel,
                                interactive,
                                active,
                                &title,
                            )
                        });
                        let hover = response.hovered() || response.has_focus();
                        let fill = if active {
                            p.soft
                        } else if interactive && hover {
                            p.secondary
                        } else {
                            p.panel
                        };
                        let line = if active {
                            p.accent
                        } else if hover && interactive {
                            p.hover
                        } else {
                            p.line
                        };
                        ui.painter().rect(
                            rect,
                            p.button_radius,
                            fill,
                            Stroke::new(1_f32, line),
                            StrokeKind::Inside,
                        );
                        let clip = body.shrink2(vec2(10., 0.));
                        let text =
                            WidgetText::from(RichText::new(&title).font(theme::medium(ui, 14.)))
                                .into_galley(
                                    ui,
                                    Some(TextWrapMode::Truncate),
                                    clip.width(),
                                    TextStyle::Button,
                                );
                        let ink = if active { p.accent } else { p.text };
                        ui.painter()
                            .with_clip_rect(clip.intersect(ui.clip_rect()))
                            .galley_with_override_text_color(
                                clip.left_center() - vec2(0., text.size().y * 0.5),
                                text,
                                ink,
                            );
                        if interactive && response.clicked() {
                            if !readonly
                                && response
                                    .interact_pointer_pos()
                                    .is_some_and(|pos| close.contains(pos))
                            {
                                action = Some(Action::Close(tab.id.clone()));
                            } else if !active {
                                action = Some(Action::Select(tab.id.clone()));
                            }
                        }
                        if response.middle_clicked() && interactive && self.tabs.len() > 1 {
                            action = Some(Action::Close(tab.id.clone()));
                        }
                        if over_close {
                            response.on_hover_text(if self.tabs.len() == 1 {
                                "Закрыть последнюю вкладку и остановить профиль"
                            } else {
                                "Закрыть вкладку"
                            });
                        } else {
                            response.on_hover_text(&title);
                        }
                        if active && reveal {
                            ui.scroll_to_rect(rect, Some(Align::Center));
                        }
                        if !readonly {
                            let hovered = interactive && over_close;
                            if hovered {
                                ui.painter().rect_filled(
                                    close,
                                    p.button_radius,
                                    p.red.gamma_multiply(0.13),
                                );
                            }
                            let stroke =
                                Stroke::new(1.5_f32, if hovered { p.red } else { p.muted });
                            let c = close.center();
                            for d in [vec2(4., 4.), vec2(4., -4.)] {
                                ui.painter().line_segment([c - d, c + d], stroke);
                            }
                        }
                    }
                });
            });
        if let Some(action) = action {
            self.command(action);
        }
    }
}
