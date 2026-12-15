use eframe::egui::*;

pub(super) fn system_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "Lucide".into(),
        FontData::from_static(include_bytes!("assets/lucide.ttf")).into(),
    );
    fonts
        .families
        .insert(FontFamily::Name("Lucide".into()), vec!["Lucide".into()]);
    #[cfg(windows)]
    {
        let Some(root) = std::env::var_os("WINDIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(root).join("Fonts");

        let mut family = fonts.families[&FontFamily::Proportional].clone();
        for (file, name) in [
            ("segoeui.ttf", "Segoe UI"),
            ("seguisb.ttf", "Segoe UI Semibold"),
        ] {
            if let Ok(data) = std::fs::read(dir.join(file)) {
                let font = FontData::from_owned(data).tweak(epaint::text::FontTweak {
                    y_offset_factor: -0.065,
                    ..Default::default()
                });
                fonts.font_data.insert(name.into(), font.into());
                family.insert(0, name.into());
                if file == "segoeui.ttf" {
                    fonts
                        .families
                        .insert(FontFamily::Proportional, family.clone());
                }
            }
        }
        fonts
            .families
            .insert(FontFamily::Name("Hutr Medium".into()), family);

        ctx.data_mut(|d| d.insert_temp(Id::new("hutr.system_fonts"), true));
    }
    ctx.set_fonts(fonts);
    ctx.data_mut(|d| d.insert_temp(Id::new("hutr.icons"), true));
}

pub(super) fn medium(ui: &Ui, size: f32) -> FontId {
    medium_font(ui.ctx(), size)
}

fn medium_font(ctx: &Context, size: f32) -> FontId {
    if ctx
        .data(|d| d.get_temp::<bool>(Id::new("hutr.system_fonts")))
        .unwrap_or_default()
    {
        FontId::new(size, FontFamily::Name("Hutr Medium".into()))
    } else {
        FontId::proportional(size)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Palette {
    pub base: Color32,
    pub side: Color32,
    pub panel: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub neon: Color32,
    pub soft: Color32,
    pub green: Color32,
    pub red: Color32,
    pub field: Color32,
    pub border: Color32,
    pub hover: Color32,
    pub primary: Color32,
    pub secondary: Color32,
    pub light: bool,
    pub card_radius: u8,
    pub dialog_radius: u8,
    pub button_radius: u8,
    pub input_radius: u8,
    pub dialog: Option<Color32>,
    pub primary_text: Color32,
}

impl Palette {
    pub fn new(light: bool) -> Self {
        let c = |d: u32, l: u32| {
            let v = if light { l } else { d };
            Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
        };
        Self {
            base: c(0x0e0e19, 0xf2f5f9),
            side: c(0x10101e, 0xffffff),
            panel: c(0x191927, 0xffffff),
            line: c(0x303043, 0xdce0eb),
            text: c(0xe9eff6, 0x202126),
            muted: c(0xacabc3, 0x60616b),
            accent: c(0xb6a3ff, 0x5d3ebd),
            neon: c(0xb6a3ff, 0x5d3ebd),
            soft: c(0x30294b, 0xeee9ff),
            green: c(0x6fdba6, 0x087354),
            red: c(0xff99a8, 0xab2643),
            field: c(0x131322, 0xf2f5f9),
            border: c(0x393951, 0xdcdce1),
            hover: c(0x74648f, 0x9898a5),
            primary: c(0x6645cc, 0x5e3fc1),
            secondary: c(0x242437, 0xedf2f8),
            light,
            card_radius: 12,
            dialog_radius: 6,
            button_radius: 7,
            input_radius: 7,
            dialog: None,
            primary_text: Color32::WHITE,
        }
    }

    pub fn apply(self, ctx: &Context) {
        let key = Id::new("hutr.palette");
        if ctx.data(|d| d.get_temp::<Self>(key)) == Some(self) {
            return;
        }
        ctx.data_mut(|d| d.insert_temp(key, self));
        let mut v = if self.light {
            Visuals::light()
        } else {
            Visuals::dark()
        };
        v.override_text_color = Some(self.text);
        v.panel_fill = self.base;
        v.window_fill = self.panel;
        v.extreme_bg_color = self.base;
        v.window_stroke = Stroke::new(1_f32, self.line);
        v.selection.bg_fill = self
            .field
            .lerp_to_gamma(self.neon, if self.light { 0.2 } else { 0.36 });
        v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, self.line);
        v.text_cursor.stroke = Stroke::new(1.7_f32, self.accent);
        v.selection.stroke = Stroke::new(1.8_f32, self.accent);
        v.hyperlink_color = self.accent;
        v.window_corner_radius = self.dialog_radius.into();
        v.menu_corner_radius = 10.into();
        v.popup_shadow = epaint::Shadow {
            offset: [0, 6],
            blur: 20,
            spread: 0,
            color: Color32::from_black_alpha(if self.light { 36 } else { 100 }),
        };
        for (item, fill, border) in [
            (&mut v.widgets.inactive, self.secondary, self.line),
            (&mut v.widgets.hovered, self.secondary, self.line),
            (&mut v.widgets.active, self.soft, self.accent),
            (&mut v.widgets.open, self.soft, self.accent),
        ] {
            item.corner_radius = self.button_radius.into();
            item.bg_fill = fill;
            item.weak_bg_fill = fill;
            item.bg_stroke = Stroke::new(1_f32, border);
            item.fg_stroke = Stroke::new(1.6_f32, self.text);
            item.expansion = 0.;
        }
        ctx.set_visuals(v);
        let button = medium_font(ctx, 14.);
        ctx.tessellation_options_mut(|options| {
            options.feathering = true;
            options.round_text_to_pixels = true;
        });
        ctx.style_mut(|s| {
            s.interaction.tooltip_delay = 0.45;
            s.spacing.item_spacing = vec2(9., 10.);
            s.spacing.button_padding = vec2(12., 7.);
            s.spacing.interact_size.y = 36.;
            s.spacing.menu_margin = Margin::same(6);
            s.visuals.interact_cursor = Some(CursorIcon::PointingHand);
            s.spacing.window_margin = Margin::same(22);
            s.spacing.combo_width = 215.;
            s.text_styles
                .insert(TextStyle::Body, FontId::proportional(15.));
            s.text_styles.insert(TextStyle::Button, button);
        });
    }

    pub fn dialog_frame(self) -> Frame {
        self.card()
            .shadow(epaint::Shadow {
                offset: [0, 10],
                blur: 32,
                spread: 0,
                color: Color32::from_black_alpha(if self.light { 44 } else { 142 }),
            })
            .fill(self.dialog.unwrap_or(self.panel))
            .corner_radius(self.dialog_radius)
    }

    pub fn card(self) -> Frame {
        Frame::new()
            .fill(self.panel)
            .shadow(epaint::Shadow {
                offset: [0, 3],
                blur: 12,
                spread: 0,
                color: Color32::from_black_alpha(if self.light { 16 } else { 65 }),
            })
            .stroke(Stroke::new(1_f32, self.line))
            .corner_radius(self.card_radius)
            .inner_margin(17)
    }
}

pub(super) fn heading(ui: &mut Ui, title: &str, size: f32) {
    ui.label(RichText::new(title).font(medium(ui, size)).strong());
}

pub(super) fn action(ui: &mut Ui, text: &str, p: Palette) -> Response {
    super::controls::primary(ui, text, p)
}

pub(super) fn wordmark(ui: &Ui, origin: Pos2, p: Palette) {
    let mut mesh = Mesh::default();
    let top = if p.light {
        Color32::from_rgb(163, 109, 243)
    } else {
        Color32::from_rgb(222, 169, 255)
    };
    let bottom = if p.light {
        Color32::from_rgb(87, 43, 191)
    } else {
        Color32::from_rgb(130, 81, 245)
    };
    for (x, y, w, h) in [(0., 1., 7., 26.), (17., 1., 7., 26.), (7., 11., 10., 6.)] {
        let start = mesh.vertices.len() as u32;
        for (a, b) in [(x, y), (x + w, y), (x + w, y + h), (x, y + h)] {
            let at = origin + vec2(a + (27. - b) * 0.20, b);
            mesh.colored_vertex(at, top.lerp_to_gamma(bottom, (b - 1.) / 26.));
        }
        mesh.add_triangle(start, start + 1, start + 2);
        mesh.add_triangle(start, start + 2, start + 3);
        if w == 7. {
            for (a, b, dx) in [(0, 3, -1.), (1, 2, 1.)] {
                let edge = mesh.vertices.len() as u32;
                for i in [a, b] {
                    mesh.colored_vertex(
                        mesh.vertices[(start + i) as usize].pos
                            + vec2(dx / ui.ctx().pixels_per_point(), 0.),
                        Color32::TRANSPARENT,
                    );
                }
                mesh.add_triangle(start + a, start + b, edge);
                mesh.add_triangle(edge, start + b, edge + 1);
            }
        }
    }
    ui.painter().add(Shape::mesh(mesh));
    let mut word = text::LayoutJob::default();
    word.append("utr", 0., TextFormat {
        font_id: medium(ui, 34.),
        color: p.text,
        italics: true,
        ..Default::default()
    });
    let galley = ui.fonts(|fonts| fonts.layout_job(word));
    ui.painter().galley(origin + vec2(26., 14.5 - galley.size().y / 2.), galley, p.text);
}

pub(super) fn hint(p: Palette, label: impl Into<String>) -> RichText {
    RichText::new(label.into()).color(p.muted.gamma_multiply(0.88))
}

pub(super) fn icon() -> IconData {
    IconData {
        rgba: include_bytes!(concat!(env!("OUT_DIR"), "/icon.rgba")).to_vec(),
        width: 32,
        height: 32,
    }
}
