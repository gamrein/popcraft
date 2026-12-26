use std::collections::HashMap;

use eframe::egui::{
    self, Align2, Color32, ColorImage, FontId, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2 as EguiVec2, epaint::Vertex,
};
use popcraft_core::{
    Command, CommandEngine, Document, LineKind, MechanismId, MechanismKind, PanelCutout, Rgb,
    Severity, SilhouetteKind, TexturePlacement2D, placement_mm_to_uv, uv_to_placement_mm,
};
use popcraft_io::image_codec::{base64_decode, decode_image_bytes, decode_image_file};
use popcraft_io::{
    AutoPopupMode, AutoPopupOptions, BaseCardStyle, TexturedModel, append_png_layer_to_document,
    generate_popup_from_model, load_textured_model, pack_pieces, punch_cutout_windows,
    read_project, write_pdf, write_project, write_svg,
};
use popcraft_math::{Vec2 as PopVec2, Vec3};
use popcraft_viewport::{Camera3D, build_sorted_render_polys};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImportModeChoice {
    Auto,
    MultiStyle,
    DepthSlices,
    CrossSlices,
    GableHouse,
}

struct ImportWizardState {
    model: Option<TexturedModel>,
    source_name: String,
    mode: ImportModeChoice,
    layers: usize,
    yaw_quarters: u8,
    swap_y_z: bool,
    base_style: BaseCardStyle,
    contour_epsilon_px: f64,
    show_raw_3d_model: bool,
    raw_model_textures: Vec<TextureHandle>,
    raw_model_textures_dirty: bool,
}

impl Default for ImportWizardState {
    fn default() -> Self {
        Self {
            model: None,
            source_name: String::new(),
            mode: ImportModeChoice::Auto,
            layers: 3,
            yaw_quarters: 0,
            swap_y_z: false,
            base_style: BaseCardStyle::ModelTopDown,
            contour_epsilon_px: 2.2,
            show_raw_3d_model: false,
            raw_model_textures: Vec::new(),
            raw_model_textures_dirty: false,
        }
    }
}

#[derive(Default)]
struct CutoutEditorState {
    enabled: bool,
    selected_index: Option<usize>,
    default_arched: bool,
    default_hinged_left: bool,
    drag_target: Option<(MechanismId, f64, f64, TexturePlacement2D)>,
    drag_start_uv: Option<(f64, f64)>,
    drag_cur_uv: Option<(f64, f64)>,
}

/// Root desktop application implementing `eframe::App` for PopCraft.
pub struct PopCraftApp {
    engine: CommandEngine,
    selected: Option<MechanismId>,
    open_angle_deg: f64,
    playing: bool,
    play_dir: f64,
    camera: Camera3D,
    sheet_zoom: f32,
    sheet_pan: EguiVec2,
    dark_mode: bool,
    status_msg: String,
    color_cursor: usize,
    gpu_textures: HashMap<String, TextureHandle>,
    textures_dirty: bool,
    import_state: ImportWizardState,
    cutout_editor: CutoutEditorState,
    dirty: bool,
}

fn mode_label_de(mode: AutoPopupMode) -> String {
    match mode {
        AutoPopupMode::Auto => "Automatisch".to_string(),
        AutoPopupMode::MultiStyle => "Multi-Style (Box/Step/Tent/V-Fold)".to_string(),
        AutoPopupMode::DepthSlices { layers } => format!("Tiefen-Ebenen ({layers} Schichten)"),
        AutoPopupMode::CrossSlices { layers } => {
            format!("Kreuz-/Schicht-Modell ({layers} Schichten)")
        }
        AutoPopupMode::GableHouse => "3D-Giebelhaus".to_string(),
    }
}

const PALETTE: [Rgb; 6] = [
    Rgb::new(76, 132, 200),
    Rgb::new(224, 122, 95),
    Rgb::new(129, 178, 154),
    Rgb::new(242, 204, 143),
    Rgb::new(155, 114, 207),
    Rgb::new(92, 184, 196),
];

impl PopCraftApp {
    pub fn new() -> Self {
        let doc = Document::sample_stage_card();
        let selected = doc.mechanisms.first().map(|m| m.id);
        Self {
            engine: CommandEngine::new(doc),
            selected,
            open_angle_deg: 135.0,
            playing: false,
            play_dir: 1.0,
            camera: Camera3D::default(),
            sheet_zoom: 1.0,
            sheet_pan: EguiVec2::ZERO,
            dark_mode: true,
            status_msg: "Bereit — 3D-Modell (.zip/.glb/.obj) importieren oder Beispielkarte bearbeiten."
                .to_string(),
            color_cursor: 3,
            gpu_textures: HashMap::new(),
            textures_dirty: false,
            import_state: ImportWizardState::default(),
            cutout_editor: CutoutEditorState::default(),
            dirty: false,
        }
    }

    fn sync_gpu_textures(&mut self, ctx: &egui::Context) {
        if self.textures_dirty {
            self.gpu_textures.clear();
            for tex in &self.engine.doc.textures {
                if let Ok(png_bytes) = base64_decode(&tex.png_base64)
                    && let Ok(mut img) = decode_image_bytes(&png_bytes)
                {
                    if !self.engine.doc.cutouts_for(&tex.slot).is_empty() {
                        punch_cutout_windows(&mut img, &self.engine.doc.cutouts, &tex.slot);
                    }
                    let color_img = ColorImage::from_rgba_unmultiplied(
                        [img.width as usize, img.height as usize],
                        &img.rgba,
                    );
                    let handle = ctx.load_texture(
                        format!("popcraft_tex_{}", tex.slot),
                        color_img,
                        TextureOptions::LINEAR,
                    );
                    self.gpu_textures.insert(tex.slot.clone(), handle);
                }
            }
            self.textures_dirty = false;
        }

        if self.import_state.raw_model_textures_dirty {
            let mut handles = Vec::new();
            if let Some(model) = &self.import_state.model {
                let primary = ColorImage::from_rgba_unmultiplied(
                    [model.texture.width as usize, model.texture.height as usize],
                    &model.texture.rgba,
                );
                handles.push(ctx.load_texture(
                    "popcraft_raw_tex_0".to_string(),
                    primary,
                    TextureOptions::LINEAR,
                ));
                for (idx, extra) in model.extra_textures.iter().enumerate() {
                    let img = ColorImage::from_rgba_unmultiplied(
                        [extra.width as usize, extra.height as usize],
                        &extra.rgba,
                    );
                    handles.push(ctx.load_texture(
                        format!("popcraft_raw_tex_{}", idx + 1),
                        img,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            self.import_state.raw_model_textures = handles;
            self.import_state.raw_model_textures_dirty = false;
        }
    }

    fn next_color(&mut self) -> Rgb {
        let c = PALETTE[self.color_cursor % PALETTE.len()];
        self.color_cursor += 1;
        c
    }

    fn export_pdf_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF (1:1 mm)", &["pdf"])
            .set_file_name("popup_card.pdf")
            .save_file()
        {
            match write_pdf(&self.engine.doc, &path) {
                Ok(()) => self.status_msg = format!("PDF exportiert: {}", path.display()),
                Err(err) => self.status_msg = format!("PDF-Fehler: {err}"),
            }
        }
    }

    fn export_svg_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("SVG (Plotter-Layer)", &["svg"])
            .set_file_name("popup_card.svg")
            .save_file()
        {
            match write_svg(&self.engine.doc, &path) {
                Ok(()) => self.status_msg = format!("SVG exportiert: {}", path.display()),
                Err(err) => self.status_msg = format!("SVG-Fehler: {err}"),
            }
        }
    }

    fn save_project_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PopCraft Projekt", &["popcraft"])
            .set_file_name("popup_card.popcraft")
            .save_file()
        {
            match write_project(&self.engine.doc, &path) {
                Ok(()) => {
                    self.dirty = false;
                    self.status_msg = format!("Projekt gespeichert: {}", path.display());
                }
                Err(err) => self.status_msg = format!("Speicherfehler: {err}"),
            }
        }
    }

    fn open_project_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PopCraft Projekt", &["popcraft"])
            .pick_file()
        {
            match read_project(&path) {
                Ok(doc) => {
                    self.selected = doc.mechanisms.first().map(|m| m.id);
                    self.engine = CommandEngine::new(doc);
                    self.textures_dirty = true;
                    self.dirty = false;
                    self.import_state.model = None;
                    self.import_state.show_raw_3d_model = false;
                    self.import_state.raw_model_textures.clear();
                    self.import_state.raw_model_textures_dirty = false;
                    self.cutout_editor.selected_index = None;
                    self.cutout_editor.drag_target = None;
                    self.cutout_editor.drag_start_uv = None;
                    self.cutout_editor.drag_cur_uv = None;
                    self.status_msg = format!("Projekt geladen: {}", path.display());
                }
                Err(err) => self.status_msg = format!("Ladefehler: {err}"),
            }
        }
    }

    fn import_png_layer_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Bild-Ebene (PNG/BMP/PPM)", &["png", "bmp", "ppm"])
            .pick_file()
        {
            match decode_image_file(&path) {
                Ok(img) => {
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("PNG-Ebene")
                        .to_string();
                    let (id, holes) =
                        append_png_layer_to_document(&mut self.engine.doc, name.clone(), &img, 0.0, 24);
                    self.selected = Some(id);
                    self.textures_dirty = true;
                    self.dirty = true;
                    self.status_msg = format!(
                        "PNG-Ebene '{name}' hinzugefügt ({holes} Innen-Ausschnitt(e), nahtloser Edge-Bleed)."
                    );
                }
                Err(err) => self.status_msg = format!("Bild-Fehler: {err}"),
            }
        }
    }

    fn import_3d_model_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("3D-Modell (.zip, .glb, .obj)", &["zip", "glb", "obj"])
            .pick_file()
        {
            match load_textured_model(&path) {
                Ok(model) => {
                    let stem = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("3D-Modell")
                        .to_string();
                    self.import_state.model = Some(model);
                    self.import_state.source_name = stem;
                    self.import_state.yaw_quarters = 0;
                    self.import_state.swap_y_z = false;
                    self.import_state.raw_model_textures_dirty = true;
                    self.rebake_imported_model();
                }
                Err(err) => self.status_msg = format!("3D-Importfehler: {err}"),
            }
        }
    }

    fn rebake_imported_model(&mut self) {
        let Some(ref model) = self.import_state.model else {
            return;
        };
        let mode = match self.import_state.mode {
            ImportModeChoice::Auto => AutoPopupMode::Auto,
            ImportModeChoice::MultiStyle => AutoPopupMode::MultiStyle,
            ImportModeChoice::DepthSlices => AutoPopupMode::DepthSlices {
                layers: self.import_state.layers.clamp(2, 5),
            },
            ImportModeChoice::CrossSlices => AutoPopupMode::CrossSlices {
                layers: self.import_state.layers.clamp(2, 5),
            },
            ImportModeChoice::GableHouse => AutoPopupMode::GableHouse,
        };
        let opts = AutoPopupOptions {
            title: format!("{} (180° Pop-Up)", self.import_state.source_name),
            mode,
            base_style: self.import_state.base_style,
            card: self.engine.doc.card.clone(),
            yaw_quarters: self.import_state.yaw_quarters,
            swap_y_z: self.import_state.swap_y_z,
            contour_epsilon_px: self.import_state.contour_epsilon_px,
        };
        let res = generate_popup_from_model(model, &opts);
        let issues = res.doc.validate().len();
        self.selected = res.doc.mechanisms.first().map(|m| m.id);
        self.engine = CommandEngine::new(res.doc);
        self.textures_dirty = true;
        self.dirty = true;
        self.cutout_editor.selected_index = None;
        self.cutout_editor.drag_target = None;
        self.cutout_editor.drag_start_uv = None;
        self.cutout_editor.drag_cur_uv = None;
        self.status_msg = format!(
            "3D-Import '{}' gebacken ({}, {} Ebene(n), {} Hinweise)",
            self.import_state.source_name,
            mode_label_de(res.chosen_mode),
            res.layer_count,
            issues
        );
    }

    fn perform_undo(&mut self) {
        if self.engine.undo() {
            self.textures_dirty = true;
            self.dirty = true;
            if let Some(idx) = self.cutout_editor.selected_index
                && idx >= self.engine.doc.cutouts.len()
            {
                self.cutout_editor.selected_index = None;
            }
        }
    }

    fn perform_redo(&mut self) {
        if self.engine.redo() {
            self.textures_dirty = true;
            self.dirty = true;
            if let Some(idx) = self.cutout_editor.selected_index
                && idx >= self.engine.doc.cutouts.len()
            {
                self.cutout_editor.selected_index = None;
            }
        }
    }

    fn draw_top_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.heading(if self.dirty { "PopCraft *" } else { "PopCraft" });
            ui.separator();

            let play_label = if self.playing { "⏸ Pause" } else { "▶ Animation" };
            if ui.button(play_label).clicked() {
                self.playing = !self.playing;
            }

            ui.label("Winkel:");
            ui.add(
                egui::Slider::new(&mut self.open_angle_deg, 0.0..=180.0)
                    .suffix("°")
                    .fixed_decimals(0),
            );
            for preset in [0.0_f64, 90.0, 135.0, 180.0] {
                if ui.small_button(format!("{preset:.0}°")).clicked() {
                    self.open_angle_deg = preset;
                    self.playing = false;
                }
            }

            ui.separator();
            if ui.button("↶ Undo").clicked() {
                self.perform_undo();
            }
            if ui.button("↷ Redo").clicked() {
                self.perform_redo();
            }

            ui.separator();
            if ui
                .selectable_label(self.cutout_editor.enabled, "✂ Fenster/Türen")
                .clicked()
            {
                self.cutout_editor.enabled = !self.cutout_editor.enabled;
                self.cutout_editor.drag_target = None;
                self.cutout_editor.drag_start_uv = None;
                self.cutout_editor.drag_cur_uv = None;
                self.status_msg = if self.cutout_editor.enabled {
                    "Ausschnitt-Modus aktiv: Auf einer Texturfläche im 2D-Bogen ziehen (Rechts-/Mittelklick = Verschieben)."
                        .to_string()
                } else {
                    "Ausschnitt-Modus beendet.".to_string()
                };
            }
            if ui.button("3D-Modell importieren…").clicked() {
                self.import_3d_model_dialog();
            }
            if ui.button("PNG-Ebene…").clicked() {
                self.import_png_layer_dialog();
            }
            if ui.button("Öffnen").clicked() {
                self.open_project_dialog();
            }
            if ui.button("Speichern").clicked() {
                self.save_project_dialog();
            }
            if ui.button("PDF 1:1").clicked() {
                self.export_pdf_dialog();
            }
            if ui.button("SVG Plotter").clicked() {
                self.export_svg_dialog();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let theme_label = if self.dark_mode { "☀ Hell" } else { "🌙 Dunkel" };
                if ui.button(theme_label).clicked() {
                    self.dark_mode = !self.dark_mode;
                    ctx.set_theme(if self.dark_mode {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                }
            });
        });
    }

    fn draw_inspector(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            // Interactive 3D-to-Pop-Up Import Wizard
            let model_info = self
                .import_state
                .model
                .as_ref()
                .map(|m| (m.tris.len(), 1 + m.extra_textures.len()));
            if let Some((tri_count, tex_count)) = model_info {
                let mut rebake = false;
                let mut pick_new = false;
                let mut close_wizard = false;

                ui.heading("3D-Import-Assistent");
                ui.label(format!(
                    "{} ({tri_count} Dreiecke, {tex_count} Textur(en))",
                    self.import_state.source_name
                ));

                ui.horizontal(|ui| {
                    ui.label("Ansicht:");
                    ui.selectable_value(
                        &mut self.import_state.show_raw_3d_model,
                        false,
                        "Pop-Up 3D",
                    );
                    ui.selectable_value(
                        &mut self.import_state.show_raw_3d_model,
                        true,
                        "Original 3D-Modell",
                    );
                });

                ui.horizontal_wrapped(|ui| {
                    ui.label("Modus:");
                    if ui
                        .selectable_value(&mut self.import_state.mode, ImportModeChoice::Auto, "Auto")
                        .changed()
                    {
                        rebake = true;
                    }
                    if ui
                        .selectable_value(
                            &mut self.import_state.mode,
                            ImportModeChoice::MultiStyle,
                            "Multi-Style",
                        )
                        .changed()
                    {
                        rebake = true;
                    }
                    if ui
                        .selectable_value(
                            &mut self.import_state.mode,
                            ImportModeChoice::DepthSlices,
                            "Tiefen-Kulisse",
                        )
                        .changed()
                    {
                        rebake = true;
                    }
                    if ui
                        .selectable_value(
                            &mut self.import_state.mode,
                            ImportModeChoice::CrossSlices,
                            "Kreuz-Modell",
                        )
                        .changed()
                    {
                        rebake = true;
                    }
                    if ui
                        .selectable_value(
                            &mut self.import_state.mode,
                            ImportModeChoice::GableHouse,
                            "3D-Haus",
                        )
                        .changed()
                    {
                        rebake = true;
                    }
                });

                if matches!(
                    self.import_state.mode,
                    ImportModeChoice::Auto
                        | ImportModeChoice::DepthSlices
                        | ImportModeChoice::CrossSlices
                ) && ui
                    .add(
                        egui::Slider::new(&mut self.import_state.layers, 2..=5)
                            .text("Tiefen-Ebenen"),
                    )
                    .changed()
                {
                    rebake = true;
                }

                ui.horizontal(|ui| {
                    ui.label("Ausrichtung:");
                    if ui.small_button("↶ -90°").clicked() {
                        self.import_state.yaw_quarters = (self.import_state.yaw_quarters + 3) % 4;
                        rebake = true;
                    }
                    if ui.small_button("↷ +90°").clicked() {
                        self.import_state.yaw_quarters = (self.import_state.yaw_quarters + 1) % 4;
                        rebake = true;
                    }
                    ui.label(format!("{}°", u16::from(self.import_state.yaw_quarters) * 90));
                });

                if ui
                    .checkbox(&mut self.import_state.swap_y_z, "Y/Z tauschen (Blender Z-up)")
                    .changed()
                {
                    rebake = true;
                }

                ui.horizontal(|ui| {
                    ui.label("Grundkarte:");
                    if ui
                        .selectable_value(
                            &mut self.import_state.base_style,
                            BaseCardStyle::ModelTopDown,
                            "Draufsicht",
                        )
                        .changed()
                    {
                        rebake = true;
                    }
                    if ui
                        .selectable_value(
                            &mut self.import_state.base_style,
                            BaseCardStyle::StorybookMeadow,
                            "Wiese",
                        )
                        .changed()
                    {
                        rebake = true;
                    }
                    if ui
                        .selectable_value(
                            &mut self.import_state.base_style,
                            BaseCardStyle::NeutralPaper,
                            "Neutral",
                        )
                        .changed()
                    {
                        rebake = true;
                    }
                });

                if ui
                    .add(
                        egui::Slider::new(&mut self.import_state.contour_epsilon_px, 0.8..=6.0)
                            .text("Kontur-Glättung (px)"),
                    )
                    .changed()
                {
                    rebake = true;
                }

                ui.horizontal(|ui| {
                    if ui.button("Neu backen").clicked() {
                        rebake = true;
                    }
                    if ui.button("Anderes 3D-Modell…").clicked() {
                        pick_new = true;
                    }
                    if ui.small_button("Schliessen").clicked() {
                        close_wizard = true;
                    }
                });

                if pick_new {
                    self.import_3d_model_dialog();
                } else if close_wizard {
                    self.import_state.model = None;
                    self.import_state.show_raw_3d_model = false;
                    self.import_state.raw_model_textures.clear();
                    self.import_state.raw_model_textures_dirty = false;
                } else if rebake {
                    self.rebake_imported_model();
                }
                ui.separator();
            }

            ui.heading("Kartenformat");
            ui.add(
                egui::Slider::new(&mut self.engine.doc.card.page_width_mm, 80.0..=260.0)
                    .text("Seitenbreite (mm)"),
            );
            ui.add(
                egui::Slider::new(&mut self.engine.doc.card.page_height_mm, 100.0..=320.0)
                    .text("Kartenhöhe (mm)"),
            );
            ui.add(
                egui::Slider::new(&mut self.engine.doc.card.glue_tab_width_mm, 4.0..=16.0)
                    .text("Klebelasche (mm)"),
            );
            ui.add(
                egui::Slider::new(&mut self.engine.doc.card.paper_thickness_mm, 0.1..=1.2)
                    .text("Papierdicke (mm)"),
            );

            ui.separator();
            ui.heading("Mechanismus hinzufügen");
            ui.horizontal_wrapped(|ui| {
                if ui.button("+ Box (Parallel)").clicked() {
                    let col = self.next_color();
                    let n = self.engine.doc.next_id;
                    self.engine.execute(Command::AddMechanism {
                        name: format!("Box {n}"),
                        color: col,
                        kind: MechanismKind::ParallelBox {
                            y_min: 40.0,
                            y_max: 100.0,
                            depth: 30.0,
                            height: 36.0,
                        },
                    });
                    self.selected = self.engine.doc.mechanisms.last().map(|m| m.id);
                }
                if ui.button("+ V-Fold").clicked() {
                    let col = self.next_color();
                    let n = self.engine.doc.next_id;
                    self.engine.execute(Command::AddMechanism {
                        name: format!("V-Fold {n}"),
                        color: col,
                        kind: MechanismKind::VFold {
                            y_origin: 105.0,
                            alpha_deg: 36.0,
                            beta_deg: 56.0,
                            length: 52.0,
                        },
                    });
                    self.selected = self.engine.doc.mechanisms.last().map(|m| m.id);
                }
                if ui.button("+ Zelt (Tent)").clicked() {
                    let col = self.next_color();
                    let n = self.engine.doc.next_id;
                    self.engine.execute(Command::AddMechanism {
                        name: format!("Tent {n}"),
                        color: col,
                        kind: MechanismKind::ParallelTent {
                            y_min: 20.0,
                            y_max: 65.0,
                            base_offset: 18.0,
                            panel_len: 30.0,
                        },
                    });
                    self.selected = self.engine.doc.mechanisms.last().map(|m| m.id);
                }
                if ui.button("+ Asym. V-Fold").clicked() {
                    let col = self.next_color();
                    let n = self.engine.doc.next_id;
                    self.engine.execute(Command::AddMechanism {
                        name: format!("AsymV {n}"),
                        color: col,
                        kind: MechanismKind::AsymmetricVFold {
                            y_origin: 95.0,
                            alpha_l_deg: 28.0,
                            alpha_r_deg: 46.0,
                            beta_l_deg: 50.0,
                            beta_r_deg: 64.0,
                            length: 52.0,
                        },
                    });
                    self.selected = self.engine.doc.mechanisms.last().map(|m| m.id);
                }
                if ui.button("+ Kulisse").clicked() {
                    let col = self.next_color();
                    let n = self.engine.doc.next_id;
                    self.engine.execute(Command::AddMechanism {
                        name: format!("Kulisse {n}"),
                        color: col,
                        kind: MechanismKind::FloatingPlane {
                            y_origin: 60.0,
                            width: 68.0,
                            height: 62.0,
                            depth: 22.0,
                            silhouette: SilhouetteKind::Pine,
                        },
                    });
                    self.selected = self.engine.doc.mechanisms.last().map(|m| m.id);
                }
                if ui.button("+ 3D-Haus").clicked() {
                    let n = self.engine.doc.next_id;
                    self.engine.execute(Command::AddMechanism {
                        name: format!("Haus {n}"),
                        color: Rgb::new(236, 224, 198),
                        kind: MechanismKind::GableHouse {
                            y_min: 48.0,
                            y_max: 118.0,
                            width: 70.0,
                            wall_height: 42.0,
                            roof_height: 34.0,
                            eaves_overhang: 5.0,
                        },
                    });
                    self.selected = self.engine.doc.mechanisms.last().map(|m| m.id);
                    self.dirty = true;
                }
                if ui.button("+ Seitenwand").clicked() {
                    let col = self.next_color();
                    let n = self.engine.doc.next_id;
                    self.engine.execute(Command::AddMechanism {
                        name: format!("Seitenwand {n}"),
                        color: col,
                        kind: MechanismKind::SideWall {
                            is_right: false,
                            x_offset: 36.0,
                            y_min: 48.0,
                            y_max: 118.0,
                            height: 44.0,
                        },
                    });
                    self.selected = self.engine.doc.mechanisms.last().map(|m| m.id);
                    self.dirty = true;
                }
                if ui.button("+ Tunnel-Rahmen").clicked() {
                    let col = self.next_color();
                    let n = self.engine.doc.next_id;
                    self.engine.execute(Command::AddMechanism {
                        name: format!("Tunnel {n}"),
                        color: col,
                        kind: MechanismKind::TunnelFrame {
                            y_origin: 72.0,
                            width: 90.0,
                            height: 68.0,
                            window_inset_x: 16.0,
                            window_bottom: 10.0,
                            window_top: 10.0,
                            arched: true,
                        },
                    });
                    self.selected = self.engine.doc.mechanisms.last().map(|m| m.id);
                    self.dirty = true;
                }
            });

            ui.separator();
            ui.heading("Mechanismen");
            let mut to_remove: Option<MechanismId> = None;
            let box_parents: Vec<(MechanismId, String)> = self
                .engine
                .doc
                .mechanisms
                .iter()
                .filter(|m| matches!(m.kind, MechanismKind::ParallelBox { .. }))
                .map(|m| (m.id, format!("#{} {}", m.id.0, m.name)))
                .collect();

            for m in &self.engine.doc.mechanisms {
                let is_sel = self.selected == Some(m.id);
                let parent_tag = m
                    .parent
                    .map_or_else(String::new, |p| format!(" [auf #{}]", p.0));
                ui.horizontal(|ui| {
                    let swatch = Color32::from_rgb(m.color.r, m.color.g, m.color.b);
                    ui.colored_label(swatch, "■");
                    if ui
                        .selectable_label(is_sel, format!("#{} {}{}", m.id.0, m.name, parent_tag))
                        .clicked()
                    {
                        self.selected = Some(m.id);
                    }
                    if ui.small_button("✕").clicked() {
                        to_remove = Some(m.id);
                    }
                });
            }
            if let Some(id) = to_remove {
                self.engine.execute(Command::RemoveMechanism { id });
                if self.selected == Some(id) {
                    self.selected = self.engine.doc.mechanisms.first().map(|m| m.id);
                }
            }

            if let Some(sel_id) = self.selected
                && let Some(m) = self.engine.doc.mechanisms.iter_mut().find(|x| x.id == sel_id)
            {
                ui.separator();
                ui.heading(format!("Parameter: {}", m.name));
                let current_label = m.parent.map_or_else(
                    || "Grundkarte".to_string(),
                    |pid| format!("Auf Box #{}", pid.0),
                );
                egui::ComboBox::from_label("Montiert auf")
                    .selected_text(current_label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut m.parent, None, "Grundkarte");
                        for (pid, label) in &box_parents {
                            if *pid != sel_id {
                                ui.selectable_value(&mut m.parent, Some(*pid), label);
                            }
                        }
                    });
                match &mut m.kind {
                    MechanismKind::ParallelBox {
                        y_min,
                        y_max,
                        depth,
                        height,
                    } => {
                        ui.add(egui::Slider::new(y_min, 0.0..=250.0).text("y_min (mm)"));
                        ui.add(egui::Slider::new(y_max, 5.0..=280.0).text("y_max (mm)"));
                        ui.add(egui::Slider::new(depth, 8.0..=120.0).text("Tiefe (mm)"));
                        ui.add(egui::Slider::new(height, 8.0..=120.0).text("Höhe (mm)"));
                    }
                    MechanismKind::ParallelTent {
                        y_min,
                        y_max,
                        base_offset,
                        panel_len,
                    } => {
                        ui.add(egui::Slider::new(y_min, 0.0..=250.0).text("y_min (mm)"));
                        ui.add(egui::Slider::new(y_max, 5.0..=280.0).text("y_max (mm)"));
                        ui.add(egui::Slider::new(base_offset, 5.0..=100.0).text("Abstand Falz (mm)"));
                        ui.add(egui::Slider::new(panel_len, 8.0..=140.0).text("Schenkel (mm)"));
                    }
                    MechanismKind::VFold {
                        y_origin,
                        alpha_deg,
                        beta_deg,
                        length,
                    } => {
                        ui.add(egui::Slider::new(y_origin, 0.0..=260.0).text("Ursprung Y (mm)"));
                        ui.add(egui::Slider::new(alpha_deg, 10.0..=80.0).text("Alpha (°)"));
                        ui.add(egui::Slider::new(beta_deg, 15.0..=85.0).text("Beta (°)"));
                        ui.add(egui::Slider::new(length, 15.0..=140.0).text("Länge (mm)"));
                    }
                    MechanismKind::AsymmetricVFold {
                        y_origin,
                        alpha_l_deg,
                        alpha_r_deg,
                        beta_l_deg,
                        beta_r_deg,
                        length,
                    } => {
                        ui.add(egui::Slider::new(y_origin, 0.0..=260.0).text("Ursprung Y (mm)"));
                        ui.add(egui::Slider::new(alpha_l_deg, 10.0..=80.0).text("Alpha L (°)"));
                        ui.add(egui::Slider::new(alpha_r_deg, 10.0..=80.0).text("Alpha R (°)"));
                        ui.add(egui::Slider::new(beta_l_deg, 15.0..=85.0).text("Beta L (°)"));
                        ui.add(egui::Slider::new(beta_r_deg, 15.0..=85.0).text("Beta R (°)"));
                        ui.add(egui::Slider::new(length, 15.0..=140.0).text("Länge (mm)"));
                    }
                    MechanismKind::FloatingPlane {
                        y_origin,
                        width,
                        height,
                        depth,
                        silhouette,
                    } => {
                        egui::ComboBox::from_label("Silhouette")
                            .selected_text(silhouette.label())
                            .show_ui(ui, |ui| {
                                for kind in SilhouetteKind::ALL {
                                    ui.selectable_value(silhouette, kind, kind.label());
                                }
                            });
                        ui.add(egui::Slider::new(y_origin, 0.0..=240.0).text("Ursprung Y (mm)"));
                        ui.add(egui::Slider::new(width, 20.0..=180.0).text("Breite (mm)"));
                        ui.add(egui::Slider::new(height, 15.0..=160.0).text("Höhe (mm)"));
                        ui.add(egui::Slider::new(depth, 5.0..=90.0).text("Abstand Z (mm)"));
                    }
                    MechanismKind::TunnelFrame {
                        y_origin,
                        width,
                        height,
                        window_inset_x,
                        window_bottom,
                        window_top,
                        arched,
                    } => {
                        ui.checkbox(arched, "Rundbogen (Arch)");
                        ui.add(egui::Slider::new(y_origin, 0.0..=240.0).text("Ursprung Y (mm)"));
                        ui.add(egui::Slider::new(width, 24.0..=180.0).text("Breite (mm)"));
                        ui.add(egui::Slider::new(height, 20.0..=160.0).text("Höhe (mm)"));
                        ui.add(egui::Slider::new(window_inset_x, 3.0..=60.0).text("Rand links/rechts (mm)"));
                        ui.add(egui::Slider::new(window_bottom, 0.0..=60.0).text("Schwelle unten (mm)"));
                        ui.add(egui::Slider::new(window_top, 3.0..=60.0).text("Bogenrand oben (mm)"));
                    }
                    MechanismKind::SideWall {
                        is_right,
                        x_offset,
                        y_min,
                        y_max,
                        height,
                    } => {
                        ui.checkbox(is_right, "Rechte Seite (+X)");
                        ui.add(egui::Slider::new(x_offset, 5.0..=120.0).text("Abstand Falz X (mm)"));
                        ui.add(egui::Slider::new(y_min, 0.0..=240.0).text("y_min (mm)"));
                        ui.add(egui::Slider::new(y_max, 5.0..=260.0).text("y_max (mm)"));
                        ui.add(egui::Slider::new(height, 15.0..=160.0).text("Höhe (mm)"));
                    }
                    MechanismKind::GableHouse {
                        y_min,
                        y_max,
                        width,
                        wall_height,
                        roof_height,
                        eaves_overhang,
                    } => {
                        ui.add(egui::Slider::new(y_min, 0.0..=220.0).text("y_min (mm)"));
                        ui.add(egui::Slider::new(y_max, 10.0..=250.0).text("y_max (mm)"));
                        ui.add(egui::Slider::new(width, 30.0..=140.0).text("Hausbreite (mm)"));
                        ui.add(egui::Slider::new(wall_height, 15.0..=90.0).text("Wandhöhe (mm)"));
                        ui.add(egui::Slider::new(roof_height, 12.0..=80.0).text("Dachhöhe (mm)"));
                        ui.add(egui::Slider::new(eaves_overhang, 0.0..=14.0).text("Dachüberstand (mm)"));
                    }
                }
            }

            ui.separator();
            ui.heading("Fenster & Klapptüren");
            if ui
                .checkbox(&mut self.cutout_editor.enabled, "✂ Im 2D-Bogen zeichnen")
                .changed()
            {
                self.cutout_editor.drag_target = None;
                self.cutout_editor.drag_start_uv = None;
                self.cutout_editor.drag_cur_uv = None;
            }
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.cutout_editor.default_arched, "Rundbogen");
                ui.checkbox(
                    &mut self.cutout_editor.default_hinged_left,
                    "Klapptür (Scharnier links)",
                );
            });

            if self.engine.doc.cutouts.is_empty() {
                ui.weak("Noch keine Ausschnitte. Modus aktivieren und auf einer Texturfläche im 2D-Bogen ziehen.");
            } else {
                let mut remove_cutout_idx: Option<usize> = None;
                for (idx, cut) in self.engine.doc.cutouts.iter().enumerate() {
                    let is_sel = self.cutout_editor.selected_index == Some(idx);
                    let icon = if cut.hinged_left { "🚪" } else { "▢" };
                    let arch_tag = if cut.arched { " (Bogen)" } else { "" };
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(
                                is_sel,
                                format!("{icon} {}{} [{}]", cut.label, arch_tag, cut.slot),
                            )
                            .clicked()
                        {
                            self.cutout_editor.selected_index = Some(idx);
                        }
                        if ui.small_button("✕").clicked() {
                            remove_cutout_idx = Some(idx);
                        }
                    });
                }
                if let Some(idx) = remove_cutout_idx {
                    self.engine.execute(Command::RemoveCutout { index: idx });
                    self.textures_dirty = true;
                    if let Some(sel) = self.cutout_editor.selected_index {
                        if sel == idx {
                            self.cutout_editor.selected_index = None;
                        } else if sel > idx {
                            self.cutout_editor.selected_index = Some(sel - 1);
                        }
                    }
                    self.status_msg = "Ausschnitt entfernt (Undo verfügbar).".to_string();
                }

                let mut mark_dirty = false;
                if let Some(sel_idx) = self.cutout_editor.selected_index
                    && let Some(cut) = self.engine.doc.cutouts.get_mut(sel_idx)
                {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("Name:");
                        ui.text_edit_singleline(&mut cut.label);
                    });
                    if ui.checkbox(&mut cut.arched, "Rundbogen").changed() {
                        mark_dirty = true;
                    }
                    if ui
                        .checkbox(&mut cut.hinged_left, "Klapptür (Scharnier links)")
                        .changed()
                    {
                        mark_dirty = true;
                    }
                    if ui
                        .add(egui::Slider::new(&mut cut.u0, 0.02..=0.94).text("Links (u0)"))
                        .changed()
                    {
                        cut.u1 = cut.u1.max((cut.u0 + 0.04).min(0.98));
                        mark_dirty = true;
                    }
                    if ui
                        .add(egui::Slider::new(&mut cut.u1, 0.06..=0.98).text("Rechts (u1)"))
                        .changed()
                    {
                        cut.u0 = cut.u0.min((cut.u1 - 0.04).max(0.02));
                        mark_dirty = true;
                    }
                    if ui
                        .add(egui::Slider::new(&mut cut.v0, 0.02..=0.94).text("Oben (v0)"))
                        .changed()
                    {
                        cut.v1 = cut.v1.max((cut.v0 + 0.04).min(0.98));
                        mark_dirty = true;
                    }
                    if ui
                        .add(egui::Slider::new(&mut cut.v1, 0.06..=0.98).text("Unten (v1)"))
                        .changed()
                    {
                        cut.v0 = cut.v0.min((cut.v1 - 0.04).max(0.02));
                        mark_dirty = true;
                    }
                }
                if mark_dirty {
                    self.textures_dirty = true;
                }
            }

            ui.separator();
            ui.heading("Live-Validierung");
            let issues = self.engine.doc.validate();
            let collisions = self.engine.doc.check_collisions();
            if issues.is_empty() && collisions.is_empty() {
                ui.colored_label(
                    Color32::from_rgb(74, 222, 128),
                    "✓ OK — flach faltbar, kein Überstand, keine Kollision",
                );
            } else {
                for issue in issues {
                    let color = match issue.severity {
                        Severity::Warning => Color32::from_rgb(251, 191, 36),
                        Severity::Error => Color32::from_rgb(248, 113, 113),
                    };
                    let resp = ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("• {}", issue.message)).color(color),
                        )
                        .sense(Sense::click()),
                    );
                    if resp.clicked() {
                        self.selected = Some(issue.mechanism_id);
                    }
                }
                for col in collisions {
                    ui.colored_label(
                        Color32::from_rgb(251, 146, 60),
                        format!("⚠ {}", col.message),
                    );
                }
            }
        });
    }

    fn draw_3d_viewport(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let resp = ui.allocate_rect(rect, Sense::drag());
        if resp.dragged() {
            let delta = resp.drag_delta();
            self.camera.yaw_rad += f64::from(delta.x) * 0.008;
            self.camera.pitch_rad = (self.camera.pitch_rad + f64::from(delta.y) * 0.008).clamp(-1.2, 1.2);
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                self.camera.distance = (self.camera.distance - f64::from(scroll) * 0.8).clamp(160.0, 950.0);
            }
        }

        let painter = ui.painter_at(rect);
        let bg = if self.dark_mode {
            Color32::from_rgb(30, 36, 48)
        } else {
            Color32::from_rgb(232, 236, 242)
        };
        painter.rect_filled(rect, 0.0, bg);

        let cx = f64::from(rect.center().x);
        let cy = f64::from(rect.center().y) + 12.0;
        let scale = (f64::from(rect.width().min(rect.height())) / 330.0).max(0.5);

        if self.import_state.show_raw_3d_model && self.import_state.model.is_some() {
            self.draw_raw_model_3d(&painter, rect, cx, cy, scale);
            return;
        }

        let polys = build_sorted_render_polys(
            &self.engine.doc,
            self.open_angle_deg,
            self.camera,
            cx,
            cy,
            scale,
            2,
        );

        for poly in polys {
            let pts: Vec<Pos2> = poly
                .points
                .into_iter()
                .map(|(px, py)| Pos2::new(px as f32, py as f32))
                .collect();

            if let Some(ref slot) = poly.texture_slot
                && let Some(tex) = self.gpu_textures.get(slot)
                && poly.uvs.len() == pts.len()
                && pts.len() >= 3
            {
                let mut mesh = Mesh::with_texture(tex.id());
                for (pos, (u, v)) in pts.iter().zip(poly.uvs.iter()) {
                    mesh.vertices.push(Vertex {
                        pos: *pos,
                        uv: Pos2::new(*u, *v),
                        color: Color32::WHITE,
                    });
                }
                for i in 1..(pts.len() - 1) {
                    mesh.indices.extend_from_slice(&[0, i as u32, (i + 1) as u32]);
                }
                painter.add(Shape::mesh(mesh));
            } else {
                let fill = Color32::from_rgb(poly.fill.r, poly.fill.g, poly.fill.b);
                // Zero-width/minimal matching stroke avoids visible grid lines inside flat solid faces
                painter.add(Shape::convex_polygon(pts, fill, Stroke::new(0.25, fill)));
            }

            let is_selected = self.selected.is_some() && poly.mechanism_id == self.selected;
            let (stroke_w, stroke_col) = if is_selected {
                (2.2, Color32::from_rgb(251, 191, 36))
            } else if poly.is_base {
                (1.0, Color32::from_rgb(148, 163, 184))
            } else {
                (1.2, Color32::from_rgb(17, 24, 39))
            };
            for ((x1, y1), (x2, y2)) in poly.border_edges {
                painter.line_segment(
                    [Pos2::new(x1 as f32, y1 as f32), Pos2::new(x2 as f32, y2 as f32)],
                    Stroke::new(stroke_w, stroke_col),
                );
            }
        }

        // Draw spine axis line
        let (x0, y0, _) = self.camera.project(Vec3::new(0.0, 0.0, 0.0), cx, cy, scale);
        let (x1, y1, _) = self.camera.project(
            Vec3::new(0.0, self.engine.doc.card.page_height_mm, 0.0),
            cx,
            cy,
            scale,
        );
        painter.line_segment(
            [Pos2::new(x0 as f32, y0 as f32), Pos2::new(x1 as f32, y1 as f32)],
            Stroke::new(1.5, Color32::from_rgb(37, 99, 235)),
        );

        let text_col = if self.dark_mode {
            Color32::from_rgb(229, 233, 240)
        } else {
            Color32::from_rgb(30, 41, 59)
        };
        painter.text(
            rect.min + egui::vec2(12.0, 10.0),
            Align2::LEFT_TOP,
            format!("3D-Ansicht — {:.0}°", self.open_angle_deg),
            FontId::proportional(14.0),
            text_col,
        );
    }

    fn draw_raw_model_3d(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        cx: f64,
        cy: f64,
        scale: f64,
    ) {
        let Some(ref model) = self.import_state.model else {
            return;
        };
        if model.tris.is_empty() {
            return;
        }

        let swap_yz = self.import_state.swap_y_z;
        let turns = self.import_state.yaw_quarters % 4;
        let transform_pt = |mut v: Vec3| -> Vec3 {
            if swap_yz {
                v = Vec3::new(v.x, v.z, -v.y);
            }
            match turns {
                1 => Vec3::new(v.z, v.y, -v.x),
                2 => Vec3::new(-v.x, v.y, -v.z),
                3 => Vec3::new(-v.z, v.y, v.x),
                _ => v,
            }
        };

        let first = transform_pt(model.tris[0].verts[0]);
        let mut bmin = first;
        let mut bmax = first;
        for tri in &model.tris {
            for &raw_v in &tri.verts {
                let v = transform_pt(raw_v);
                bmin.x = bmin.x.min(v.x);
                bmin.y = bmin.y.min(v.y);
                bmin.z = bmin.z.min(v.z);
                bmax.x = bmax.x.max(v.x);
                bmax.y = bmax.y.max(v.y);
                bmax.z = bmax.z.max(v.z);
            }
        }

        let center = (bmin + bmax) * 0.5;
        let size = bmax - bmin;
        let max_dim = size.x.max(size.y).max(size.z).max(1e-6);
        let fit_scale = 140.0 / max_dim;
        let to_world = |v: Vec3| -> Vec3 {
            Vec3::new(
                (v.x - center.x) * fit_scale,
                95.0 + (v.y - center.y) * fit_scale,
                15.0 + (v.z - center.z) * fit_scale,
            )
        };

        // Reference ground grid beneath the model + green "VORNE" (+Z) orientation arrow
        let ground_y = 95.0 + (bmin.y - center.y) * fit_scale;
        let grid_col = if self.dark_mode {
            Color32::from_rgba_unmultiplied(148, 163, 184, 70)
        } else {
            Color32::from_rgba_unmultiplied(71, 85, 105, 80)
        };
        for step in -2..=2 {
            let offset = f64::from(step) * 40.0;
            let (ax, ay, _) = self
                .camera
                .project(Vec3::new(offset, ground_y, 15.0 - 80.0), cx, cy, scale);
            let (bx, by, _) = self
                .camera
                .project(Vec3::new(offset, ground_y, 15.0 + 80.0), cx, cy, scale);
            painter.line_segment(
                [Pos2::new(ax as f32, ay as f32), Pos2::new(bx as f32, by as f32)],
                Stroke::new(1.0, grid_col),
            );
            let (cx0, cy0, _) = self
                .camera
                .project(Vec3::new(-80.0, ground_y, 15.0 + offset), cx, cy, scale);
            let (dx0, dy0, _) = self
                .camera
                .project(Vec3::new(80.0, ground_y, 15.0 + offset), cx, cy, scale);
            painter.line_segment(
                [Pos2::new(cx0 as f32, cy0 as f32), Pos2::new(dx0 as f32, dy0 as f32)],
                Stroke::new(1.0, grid_col),
            );
        }

        let arrow_col = Color32::from_rgb(74, 222, 128);
        let (a0x, a0y, _) = self
            .camera
            .project(Vec3::new(0.0, ground_y, 15.0 + 55.0), cx, cy, scale);
        let (a1x, a1y, _) = self
            .camera
            .project(Vec3::new(0.0, ground_y, 15.0 + 96.0), cx, cy, scale);
        let (alx, aly, _) = self
            .camera
            .project(Vec3::new(-8.0, ground_y, 15.0 + 84.0), cx, cy, scale);
        let (arx, ary, _) = self
            .camera
            .project(Vec3::new(8.0, ground_y, 15.0 + 84.0), cx, cy, scale);
        let tip = Pos2::new(a1x as f32, a1y as f32);
        painter.line_segment(
            [Pos2::new(a0x as f32, a0y as f32), tip],
            Stroke::new(2.0, arrow_col),
        );
        painter.line_segment([tip, Pos2::new(alx as f32, aly as f32)], Stroke::new(2.0, arrow_col));
        painter.line_segment([tip, Pos2::new(arx as f32, ary as f32)], Stroke::new(2.0, arrow_col));
        painter.text(
            tip + egui::vec2(6.0, 2.0),
            Align2::LEFT_TOP,
            "VORNE",
            FontId::proportional(11.0),
            arrow_col,
        );

        let light = Vec3::new(0.45, 0.55, 0.70).normalized();
        let has_gpu_tex = !self.import_state.raw_model_textures.is_empty();
        struct RawTri2D {
            depth: f64,
            tex_idx: usize,
            pts: [Pos2; 3],
            uvs: [Pos2; 3],
            shade_col: Color32,
            fallback_col: Color32,
        }
        let mut tris_2d: Vec<RawTri2D> = Vec::with_capacity(model.tris.len());
        for tri in &model.tris {
            let v0 = to_world(transform_pt(tri.verts[0]));
            let v1 = to_world(transform_pt(tri.verts[1]));
            let v2 = to_world(transform_pt(tri.verts[2]));
            let p0 = self.camera.project(v0, cx, cy, scale);
            let p1 = self.camera.project(v1, cx, cy, scale);
            let p2 = self.camera.project(v2, cx, cy, scale);
            let depth = (p0.2 + p1.2 + p2.2) / 3.0;

            let normal = (v1 - v0).cross(v2 - v0).normalized();
            let shade = 0.58 + 0.42 * normal.dot(light).abs();
            let s_byte = (shade * 255.0).clamp(0.0, 255.0) as u8;
            let shade_col = Color32::from_rgb(s_byte, s_byte, s_byte);

            let u_base = ((tri.uvs[0].x + tri.uvs[1].x + tri.uvs[2].x) / 3.0).floor();
            let v_base = ((tri.uvs[0].y + tri.uvs[1].y + tri.uvs[2].y) / 3.0).floor();
            let uv0 = Pos2::new(
                (tri.uvs[0].x - u_base).clamp(0.0, 1.0) as f32,
                (1.0 - (tri.uvs[0].y - v_base)).clamp(0.0, 1.0) as f32,
            );
            let uv1 = Pos2::new(
                (tri.uvs[1].x - u_base).clamp(0.0, 1.0) as f32,
                (1.0 - (tri.uvs[1].y - v_base)).clamp(0.0, 1.0) as f32,
            );
            let uv2 = Pos2::new(
                (tri.uvs[2].x - u_base).clamp(0.0, 1.0) as f32,
                (1.0 - (tri.uvs[2].y - v_base)).clamp(0.0, 1.0) as f32,
            );

            let fallback_col = if has_gpu_tex {
                Color32::WHITE
            } else {
                let uv_mid = (tri.uvs[0] + tri.uvs[1] + tri.uvs[2]) * (1.0 / 3.0);
                let px = model.texture_at(tri.tex_idx).sample_uv(uv_mid);
                Color32::from_rgb(
                    (f64::from(px[0]) * shade).clamp(0.0, 255.0) as u8,
                    (f64::from(px[1]) * shade).clamp(0.0, 255.0) as u8,
                    (f64::from(px[2]) * shade).clamp(0.0, 255.0) as u8,
                )
            };
            tris_2d.push(RawTri2D {
                depth,
                tex_idx: tri.tex_idx,
                pts: [
                    Pos2::new(p0.0 as f32, p0.1 as f32),
                    Pos2::new(p1.0 as f32, p1.1 as f32),
                    Pos2::new(p2.0 as f32, p2.1 as f32),
                ],
                uvs: [uv0, uv1, uv2],
                shade_col,
                fallback_col,
            });
        }

        // Back-to-front Painter's sort (larger projected rz is closer to camera)
        tris_2d.sort_by(|a, b| a.depth.total_cmp(&b.depth));

        // Batch consecutive triangles with the same texture into a single textured GPU mesh
        let mut active_tex: Option<usize> = None;
        let mut active_mesh: Option<Mesh> = None;
        for tri in tris_2d {
            let tex_handle = if has_gpu_tex {
                self.import_state
                    .raw_model_textures
                    .get(tri.tex_idx)
                    .or_else(|| self.import_state.raw_model_textures.first())
            } else {
                None
            };
            let batch_key = tex_handle.map(|_| {
                if tri.tex_idx < self.import_state.raw_model_textures.len() {
                    tri.tex_idx
                } else {
                    0
                }
            });
            if active_mesh.is_none() || active_tex != batch_key {
                if let Some(finished) = active_mesh.take() {
                    painter.add(Shape::mesh(finished));
                }
                active_tex = batch_key;
                active_mesh = Some(match tex_handle {
                    Some(handle) => Mesh::with_texture(handle.id()),
                    None => Mesh::default(),
                });
            }
            if let Some(mesh) = active_mesh.as_mut() {
                let base = mesh.vertices.len() as u32;
                let use_tex = tex_handle.is_some();
                for k in 0..3 {
                    mesh.vertices.push(Vertex {
                        pos: tri.pts[k],
                        uv: if use_tex { tri.uvs[k] } else { Pos2::ZERO },
                        color: if use_tex {
                            tri.shade_col
                        } else {
                            tri.fallback_col
                        },
                    });
                }
                mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
            }
        }
        if let Some(finished) = active_mesh {
            painter.add(Shape::mesh(finished));
        }

        let text_col = if self.dark_mode {
            Color32::from_rgb(229, 233, 240)
        } else {
            Color32::from_rgb(30, 41, 59)
        };
        painter.text(
            rect.min + egui::vec2(12.0, 10.0),
            Align2::LEFT_TOP,
            format!(
                "Original 3D-Modell: {} ({} Dreiecke) — Ziehen = Drehen, Mausrad = Zoom",
                self.import_state.source_name,
                model.tris.len()
            ),
            FontId::proportional(14.0),
            text_col,
        );
    }

    fn draw_2d_viewport(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let pan_button = ui.input(|i| {
            i.pointer.button_down(egui::PointerButton::Secondary)
                || i.pointer.button_down(egui::PointerButton::Middle)
        });
        if resp.dragged() && (!self.cutout_editor.enabled || pan_button) {
            self.sheet_pan += resp.drag_delta();
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let factor = (1.0 + scroll * 0.002).clamp(0.8, 1.25);
                self.sheet_zoom = (self.sheet_zoom * factor).clamp(0.35, 5.0);
            }
        }
        let clicked_pos = if resp.clicked() {
            resp.interact_pointer_pos()
        } else {
            None
        };

        let painter = ui.painter_at(rect);
        let bg = if self.dark_mode {
            Color32::from_rgb(24, 28, 36)
        } else {
            Color32::from_rgb(242, 244, 247)
        };
        painter.rect_filled(rect, 0.0, bg);

        let spread_w = self.engine.doc.card.spread_width_mm();
        let spread_h = self.engine.doc.card.page_height_mm;
        let parts_top_mm = spread_h + 14.0;
        let packed = pack_pieces(&self.engine.doc, spread_w + 20.0, 0.0, 10.0);
        let parts_bottom_mm = packed
            .iter()
            .map(|p| parts_top_mm + p.y + p.piece.height)
            .fold(spread_h, f64::max);
        let fit_scale = ((f64::from(rect.width()) - 40.0) / spread_w.max(100.0))
            .min((f64::from(rect.height()) - 56.0) / parts_bottom_mm.max(100.0))
            .max(0.4) as f32;
        let px_per_mm = fit_scale * self.sheet_zoom;

        let origin = rect.min + egui::vec2(20.0, 38.0) + self.sheet_pan;
        let to_screen = |x_mm: f64, y_mm: f64| -> Pos2 {
            origin + egui::vec2(x_mm as f32 * px_per_mm, y_mm as f32 * px_per_mm)
        };
        let to_mm = |p: Pos2| -> (f64, f64) {
            (
                f64::from((p.x - origin.x) / px_per_mm),
                f64::from((p.y - origin.y) / px_per_mm),
            )
        };

        // Base card spread rect
        let card_rect = Rect::from_min_max(to_screen(0.0, 0.0), to_screen(spread_w, spread_h));
        painter.rect_filled(card_rect, 0.0, Color32::from_rgb(250, 247, 240));
        if let Some(ref bslot) = self.engine.doc.base_texture_slot
            && let Some(tex) = self.gpu_textures.get(bslot)
        {
            painter.image(
                tex.id(),
                card_rect,
                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        painter.rect_stroke(
            card_rect,
            0.0,
            Stroke::new(1.2, Color32::from_rgb(30, 30, 30)),
            StrokeKind::Inside,
        );

        // Spine line
        let half_w = self.engine.doc.card.page_width_mm;
        painter.line_segment(
            [to_screen(half_w, 0.0), to_screen(half_w, spread_h)],
            Stroke::new(1.2, Color32::from_rgb(37, 99, 235)),
        );

        let mut hit_selected: Option<MechanismId> = None;

        // Glue targets on base card (root mechanisms only; nested children show on parent deck)
        let tab_w = self.engine.doc.card.glue_tab_width_mm;
        for m in &self.engine.doc.mechanisms {
            if m.parent.is_some() {
                continue;
            }
            let is_sel = self.selected == Some(m.id);
            for gt in m.glue_targets_on_spread(tab_w) {
                let pts: Vec<Pos2> = gt
                    .quad
                    .iter()
                    .map(|p| to_screen(half_w + p.x, spread_h - p.y))
                    .collect();
                if let Some(cp) = clicked_pos
                    && let Some(bbox) = poly_bbox(&pts)
                    && bbox.contains(cp)
                {
                    hit_selected = Some(m.id);
                }
                let fill = Color32::from_rgba_unmultiplied(
                    gt.color.r,
                    gt.color.g,
                    gt.color.b,
                    if is_sel { 95 } else { 55 },
                );
                let stroke = if is_sel {
                    Stroke::new(2.0, Color32::from_rgb(251, 191, 36))
                } else {
                    Stroke::new(1.0, Color32::from_rgb(gt.color.r, gt.color.g, gt.color.b))
                };
                painter.add(Shape::convex_polygon(pts.clone(), fill, stroke));
                let cx = pts.iter().map(|p| p.x).sum::<f32>() * 0.25;
                let cy = pts.iter().map(|p| p.y).sum::<f32>() * 0.25;
                painter.text(
                    Pos2::new(cx, cy),
                    Align2::CENTER_CENTER,
                    &gt.label,
                    FontId::proportional(10.0),
                    Color32::from_rgb(30, 30, 30),
                );
            }
        }

        // Packed cut pieces below the card (including embedded child glue targets)
        for pp in &packed {
            let ox = pp.x;
            let oy = parts_top_mm + pp.y;
            let piece_rect = Rect::from_min_max(
                to_screen(ox, oy),
                to_screen(ox + pp.piece.width, oy + pp.piece.height),
            );
            if let Some(cp) = clicked_pos
                && piece_rect.contains(cp)
            {
                hit_selected = Some(pp.piece.id);
            }
            let is_sel = self.selected == Some(pp.piece.id);
            if is_sel {
                painter.rect_stroke(
                    piece_rect.expand(3.0),
                    2.0,
                    Stroke::new(1.6, Color32::from_rgb(251, 191, 36)),
                    StrokeKind::Outside,
                );
            }
            painter.text(
                to_screen(ox, oy - 3.0),
                Align2::LEFT_BOTTOM,
                format!("{} (#{})", pp.piece.label, pp.piece.id.0),
                FontId::proportional(10.0),
                if is_sel {
                    Color32::from_rgb(251, 191, 36)
                } else if self.dark_mode {
                    Color32::from_rgb(203, 213, 225)
                } else {
                    Color32::from_rgb(30, 41, 59)
                },
            );
            // Light paper backing behind cut piece so transparent texture regions read like cardstock
            painter.rect_filled(piece_rect, 1.5, Color32::from_rgb(248, 245, 236));
            // Color-tinted glue tabs (blend seamlessly into meadow/walls when assembled)
            for (quad, rgb) in &pp.piece.glue_tab_fills {
                let pts: Vec<Pos2> = quad
                    .iter()
                    .map(|p| to_screen(ox + p.x, oy + p.y))
                    .collect();
                painter.add(Shape::convex_polygon(
                    pts,
                    Color32::from_rgb(rgb.r, rgb.g, rgb.b),
                    Stroke::NONE,
                ));
            }
            if let Some(ref slot) = pp.piece.texture_slot
                && let Some((tx, ty, tw, th)) = pp.piece.texture_rect
                && let Some(tex) = self.gpu_textures.get(slot)
            {
                let img_rect = Rect::from_min_max(
                    to_screen(ox + tx, oy + ty),
                    to_screen(ox + tx + tw, oy + ty + th),
                );
                painter.image(
                    tex.id(),
                    img_rect,
                    Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            for tp in &pp.piece.extra_textures {
                if let Some(tex) = self.gpu_textures.get(&tp.slot) {
                    let tl = to_screen(ox + tp.x, oy + tp.y);
                    let tr = to_screen(ox + tp.x + tp.w, oy + tp.y);
                    let br = to_screen(ox + tp.x + tp.w, oy + tp.y + tp.h);
                    let bl = to_screen(ox + tp.x, oy + tp.y + tp.h);
                    let uvs = match tp.rot_quarters % 4 {
                        1 => [
                            Pos2::new(0.0, 1.0),
                            Pos2::new(0.0, 0.0),
                            Pos2::new(1.0, 0.0),
                            Pos2::new(1.0, 1.0),
                        ],
                        2 => [
                            Pos2::new(1.0, 1.0),
                            Pos2::new(0.0, 1.0),
                            Pos2::new(0.0, 0.0),
                            Pos2::new(1.0, 0.0),
                        ],
                        3 => [
                            Pos2::new(1.0, 0.0),
                            Pos2::new(1.0, 1.0),
                            Pos2::new(0.0, 1.0),
                            Pos2::new(0.0, 0.0),
                        ],
                        _ => [
                            Pos2::new(0.0, 0.0),
                            Pos2::new(1.0, 0.0),
                            Pos2::new(1.0, 1.0),
                            Pos2::new(0.0, 1.0),
                        ],
                    };
                    let mut mesh = egui::Mesh::with_texture(tex.id());
                    let pts = [tl, tr, br, bl];
                    for i in 0..4 {
                        mesh.vertices.push(egui::epaint::Vertex {
                            pos: pts[i],
                            uv: uvs[i],
                            color: Color32::WHITE,
                        });
                    }
                    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
                    painter.add(egui::Shape::mesh(mesh));
                }
            }
            for seg in &pp.piece.segments {
                let p0 = to_screen(ox + seg.a.x, oy + seg.a.y);
                let p1 = to_screen(ox + seg.b.x, oy + seg.b.y);
                match seg.kind {
                    LineKind::Cut => {
                        painter.line_segment([p0, p1], Stroke::new(1.4, Color32::from_rgb(17, 24, 39)));
                    }
                    LineKind::Mountain => {
                        draw_dashed_segment(
                            &painter,
                            p0,
                            p1,
                            &[7.0, 4.0],
                            Stroke::new(2.2, Color32::from_rgba_unmultiplied(255, 255, 255, 190)),
                        );
                        draw_dashed_segment(
                            &painter,
                            p0,
                            p1,
                            &[7.0, 4.0],
                            Stroke::new(1.5, Color32::from_rgb(220, 38, 38)),
                        );
                    }
                    LineKind::Valley => {
                        draw_dashed_segment(
                            &painter,
                            p0,
                            p1,
                            &[7.0, 3.0, 2.0, 3.0],
                            Stroke::new(2.2, Color32::from_rgba_unmultiplied(255, 255, 255, 190)),
                        );
                        draw_dashed_segment(
                            &painter,
                            p0,
                            p1,
                            &[7.0, 3.0, 2.0, 3.0],
                            Stroke::new(1.5, Color32::from_rgb(37, 99, 235)),
                        );
                    }
                    LineKind::GlueArea => {}
                }
            }
            for (pos, text) in &pp.piece.annotations {
                let p = to_screen(ox + pos.x, oy + pos.y);
                let pill_w = (text.len() as f32 * 5.6).max(16.0) + 6.0;
                let pill = Rect::from_center_size(p, EguiVec2::new(pill_w, 13.0));
                painter.rect_filled(pill, 2.5, Color32::from_rgba_unmultiplied(255, 252, 244, 225));
                painter.text(
                    p,
                    Align2::CENTER_CENTER,
                    text,
                    FontId::proportional(9.0),
                    Color32::from_rgb(24, 24, 27),
                );
            }
            for gt in &pp.piece.embedded_targets {
                let pts: Vec<Pos2> = gt
                    .quad
                    .iter()
                    .map(|p| to_screen(ox + p.x, oy + p.y))
                    .collect();
                if let Some(cp) = clicked_pos
                    && let Some(bbox) = poly_bbox(&pts)
                    && bbox.contains(cp)
                {
                    hit_selected = Some(gt.id);
                }
                let child_sel = self.selected == Some(gt.id);
                let fill = Color32::from_rgba_unmultiplied(
                    gt.color.r,
                    gt.color.g,
                    gt.color.b,
                    if child_sel { 110 } else { 65 },
                );
                let stroke = if child_sel {
                    Stroke::new(2.0, Color32::from_rgb(251, 191, 36))
                } else {
                    Stroke::new(1.0, Color32::from_rgb(gt.color.r, gt.color.g, gt.color.b))
                };
                painter.add(Shape::convex_polygon(pts.clone(), fill, stroke));
                let cx = pts.iter().map(|p| p.x).sum::<f32>() * 0.25;
                let cy = pts.iter().map(|p| p.y).sum::<f32>() * 0.25;
                painter.text(
                    Pos2::new(cx, cy),
                    Align2::CENTER_CENTER,
                    &gt.label,
                    FontId::proportional(9.5),
                    Color32::from_rgb(20, 20, 20),
                );
            }
        }

        // Draw selected cutout highlight on all matching textured placements
        if let Some(sel_idx) = self.cutout_editor.selected_index
            && let Some(cut) = self.engine.doc.cutouts.get(sel_idx)
        {
            for pp in &packed {
                let ox = pp.x;
                let oy = parts_top_mm + pp.y;
                let draw_hl = |tp: &TexturePlacement2D| {
                    let a = uv_to_placement_mm(cut.u0, cut.v0, tp);
                    let b = uv_to_placement_mm(cut.u1, cut.v0, tp);
                    let c = uv_to_placement_mm(cut.u1, cut.v1, tp);
                    let d = uv_to_placement_mm(cut.u0, cut.v1, tp);
                    let pts = vec![
                        to_screen(ox + a.x, oy + a.y),
                        to_screen(ox + b.x, oy + b.y),
                        to_screen(ox + c.x, oy + c.y),
                        to_screen(ox + d.x, oy + d.y),
                    ];
                    painter.add(Shape::convex_polygon(
                        pts,
                        Color32::from_rgba_unmultiplied(251, 191, 36, 55),
                        Stroke::new(2.0, Color32::from_rgb(251, 191, 36)),
                    ));
                    if cut.hinged_left {
                        painter.line_segment(
                            [to_screen(ox + a.x, oy + a.y), to_screen(ox + d.x, oy + d.y)],
                            Stroke::new(2.5, Color32::from_rgb(220, 38, 38)),
                        );
                    }
                };
                for tp in &pp.piece.extra_textures {
                    if tp.slot == cut.slot {
                        draw_hl(tp);
                    }
                }
                if let Some(ref slot) = pp.piece.texture_slot
                    && slot == &cut.slot
                    && let Some((tx, ty, tw, th)) = pp.piece.texture_rect
                {
                    let tp = TexturePlacement2D {
                        slot: slot.clone(),
                        x: tx,
                        y: ty,
                        w: tw,
                        h: th,
                        rot_quarters: 0,
                    };
                    draw_hl(&tp);
                }
            }
        }

        // Interactive cutout drawing (click-drag on any textured panel in cutout mode)
        if self.cutout_editor.enabled && !pan_button {
            if resp.drag_started()
                && let Some(p) = resp.interact_pointer_pos()
            {
                let (mx, my) = to_mm(p);
                self.cutout_editor.drag_target = None;
                self.cutout_editor.drag_start_uv = None;
                self.cutout_editor.drag_cur_uv = None;
                'find_tp: for pp in &packed {
                    let ox = pp.x;
                    let oy = parts_top_mm + pp.y;
                    let lx = mx - ox;
                    let ly = my - oy;
                    for tp in &pp.piece.extra_textures {
                        if lx >= tp.x && lx <= tp.x + tp.w && ly >= tp.y && ly <= tp.y + tp.h {
                            let uv = placement_mm_to_uv(PopVec2::new(lx, ly), tp);
                            self.cutout_editor.drag_target = Some((pp.piece.id, ox, oy, tp.clone()));
                            self.cutout_editor.drag_start_uv = Some((uv.x, uv.y));
                            self.cutout_editor.drag_cur_uv = Some((uv.x, uv.y));
                            break 'find_tp;
                        }
                    }
                    if let Some(ref slot) = pp.piece.texture_slot
                        && let Some((tx, ty, tw, th)) = pp.piece.texture_rect
                        && lx >= tx
                        && lx <= tx + tw
                        && ly >= ty
                        && ly <= ty + th
                    {
                        let tp = TexturePlacement2D {
                            slot: slot.clone(),
                            x: tx,
                            y: ty,
                            w: tw,
                            h: th,
                            rot_quarters: 0,
                        };
                        let uv = placement_mm_to_uv(PopVec2::new(lx, ly), &tp);
                        self.cutout_editor.drag_target = Some((pp.piece.id, ox, oy, tp));
                        self.cutout_editor.drag_start_uv = Some((uv.x, uv.y));
                        self.cutout_editor.drag_cur_uv = Some((uv.x, uv.y));
                        break 'find_tp;
                    }
                }
            }

            if resp.dragged()
                && let Some(p) = resp.interact_pointer_pos()
                && let Some((_, ox, oy, ref tp)) = self.cutout_editor.drag_target
            {
                let (mx, my) = to_mm(p);
                let uv = placement_mm_to_uv(PopVec2::new(mx - ox, my - oy), tp);
                self.cutout_editor.drag_cur_uv = Some((uv.x, uv.y));
            }

            if let (Some((_, ox, oy, tp)), Some((su, sv)), Some((cu, cv))) = (
                &self.cutout_editor.drag_target,
                self.cutout_editor.drag_start_uv,
                self.cutout_editor.drag_cur_uv,
            ) {
                let u0 = su.min(cu);
                let u1 = su.max(cu);
                let v0 = sv.min(cv);
                let v1 = sv.max(cv);
                let a = uv_to_placement_mm(u0, v0, tp);
                let b = uv_to_placement_mm(u1, v0, tp);
                let c = uv_to_placement_mm(u1, v1, tp);
                let d = uv_to_placement_mm(u0, v1, tp);
                let pts = vec![
                    to_screen(*ox + a.x, *oy + a.y),
                    to_screen(*ox + b.x, *oy + b.y),
                    to_screen(*ox + c.x, *oy + c.y),
                    to_screen(*ox + d.x, *oy + d.y),
                ];
                painter.add(Shape::convex_polygon(
                    pts,
                    Color32::from_rgba_unmultiplied(56, 189, 248, 70),
                    Stroke::new(1.8, Color32::from_rgb(56, 189, 248)),
                ));
                if self.cutout_editor.default_arched {
                    let u_mid = f64::midpoint(u0, u1);
                    let half_du = (u1 - u0) * 0.5;
                    let arch_h = half_du.min((v1 - v0) * 0.45);
                    if arch_h > 1e-4 {
                        let v_spring = v0 + arch_h;
                        let mut prev_mm = uv_to_placement_mm(u1, v_spring, tp);
                        for step in 1..=8usize {
                            let ang = (step as f64) * std::f64::consts::PI / 8.0;
                            let cur_mm = uv_to_placement_mm(
                                u_mid + half_du * ang.cos(),
                                v_spring - arch_h * ang.sin(),
                                tp,
                            );
                            painter.line_segment(
                                [
                                    to_screen(*ox + prev_mm.x, *oy + prev_mm.y),
                                    to_screen(*ox + cur_mm.x, *oy + cur_mm.y),
                                ],
                                Stroke::new(1.8, Color32::from_rgb(250, 204, 21)),
                            );
                            prev_mm = cur_mm;
                        }
                    }
                }
                if self.cutout_editor.default_hinged_left {
                    painter.line_segment(
                        [
                            to_screen(*ox + a.x, *oy + a.y),
                            to_screen(*ox + d.x, *oy + d.y),
                        ],
                        Stroke::new(2.5, Color32::from_rgb(220, 38, 38)),
                    );
                }
            }

            if resp.drag_stopped() {
                if let (Some((mid, _, _, tp)), Some((su, sv)), Some((cu, cv))) = (
                    self.cutout_editor.drag_target.take(),
                    self.cutout_editor.drag_start_uv.take(),
                    self.cutout_editor.drag_cur_uv.take(),
                ) {
                    let u0 = su.min(cu).clamp(0.02, 0.98);
                    let u1 = su.max(cu).clamp(0.02, 0.98);
                    let v0 = sv.min(cv).clamp(0.02, 0.98);
                    let v1 = sv.max(cv).clamp(0.02, 0.98);
                    if u1 - u0 >= 0.04 && v1 - v0 >= 0.04 {
                        let next_n = self.engine.doc.cutouts.len() + 1;
                        let label = if self.cutout_editor.default_hinged_left {
                            format!("Tür {next_n}")
                        } else {
                            format!("Fenster {next_n}")
                        };
                        let slot = tp.slot;
                        let cutout = PanelCutout {
                            slot: slot.clone(),
                            u0,
                            v0,
                            u1,
                            v1,
                            arched: self.cutout_editor.default_arched,
                            hinged_left: self.cutout_editor.default_hinged_left,
                            label: label.clone(),
                        };
                        self.engine.execute(Command::AddCutout { cutout });
                        self.cutout_editor.selected_index =
                            Some(self.engine.doc.cutouts.len() - 1);
                        self.selected = Some(mid);
                        self.textures_dirty = true;
                        self.status_msg = format!("Ausschnitt '{label}' auf [{slot}] erstellt.");
                    }
                } else {
                    self.cutout_editor.drag_target = None;
                    self.cutout_editor.drag_start_uv = None;
                    self.cutout_editor.drag_cur_uv = None;
                }
            }

            // Clicking inside an existing cutout selects it for editing in the Inspector
            if let Some(cp) = clicked_pos {
                let (mx, my) = to_mm(cp);
                let mut found_cut: Option<usize> = None;
                'hit_cut: for (idx, cut) in self.engine.doc.cutouts.iter().enumerate() {
                    for pp in &packed {
                        let lx = mx - pp.x;
                        let ly = my - (parts_top_mm + pp.y);
                        for tp in &pp.piece.extra_textures {
                            if tp.slot == cut.slot
                                && lx >= tp.x
                                && lx <= tp.x + tp.w
                                && ly >= tp.y
                                && ly <= tp.y + tp.h
                            {
                                let uv = placement_mm_to_uv(PopVec2::new(lx, ly), tp);
                                if uv.x >= cut.u0
                                    && uv.x <= cut.u1
                                    && uv.y >= cut.v0
                                    && uv.y <= cut.v1
                                {
                                    found_cut = Some(idx);
                                    break 'hit_cut;
                                }
                            }
                        }
                        if let Some(ref slot) = pp.piece.texture_slot
                            && slot == &cut.slot
                            && let Some((tx, ty, tw, th)) = pp.piece.texture_rect
                            && lx >= tx
                            && lx <= tx + tw
                            && ly >= ty
                            && ly <= ty + th
                        {
                            let tp = TexturePlacement2D {
                                slot: slot.clone(),
                                x: tx,
                                y: ty,
                                w: tw,
                                h: th,
                                rot_quarters: 0,
                            };
                            let uv = placement_mm_to_uv(PopVec2::new(lx, ly), &tp);
                            if uv.x >= cut.u0
                                && uv.x <= cut.u1
                                && uv.y >= cut.v0
                                && uv.y <= cut.v1
                            {
                                found_cut = Some(idx);
                                break 'hit_cut;
                            }
                        }
                    }
                }
                if let Some(idx) = found_cut {
                    self.cutout_editor.selected_index = Some(idx);
                    self.status_msg = format!(
                        "Ausschnitt ausgewählt: {}",
                        self.engine.doc.cutouts[idx].label
                    );
                } else if let Some(id) = hit_selected {
                    self.selected = Some(id);
                }
            }
        } else if let Some(id) = hit_selected {
            self.selected = Some(id);
            self.status_msg = format!("Ausgewählt: #{id_num}", id_num = id.0);
        }

        let text_col = if self.dark_mode {
            Color32::from_rgb(229, 233, 240)
        } else {
            Color32::from_rgb(30, 41, 59)
        };
        let header_text = if self.cutout_editor.enabled {
            "2D-Schnittbogen — ✂ Ausschnitt-Modus (auf Textur ziehen)"
        } else {
            "2D-Schnittbogen (Klicken wählt Mechanismus)"
        };
        painter.text(
            rect.min + egui::vec2(12.0, 10.0),
            Align2::LEFT_TOP,
            header_text,
            FontId::proportional(14.0),
            text_col,
        );
        // Bottom legend bar for fold & glue conventions
        let legend_rect = Rect::from_min_max(
            Pos2::new(rect.min.x + 8.0, rect.max.y - 24.0),
            Pos2::new(rect.max.x - 8.0, rect.max.y - 6.0),
        );
        painter.rect_filled(
            legend_rect,
            3.0,
            if self.dark_mode {
                Color32::from_rgba_unmultiplied(15, 23, 42, 220)
            } else {
                Color32::from_rgba_unmultiplied(241, 245, 249, 230)
            },
        );
        let has_gable = self
            .engine
            .doc
            .mechanisms
            .iter()
            .any(|m| matches!(m.kind, MechanismKind::GableHouse { .. }));
        let has_cross_model = self
            .engine
            .doc
            .mechanisms
            .iter()
            .any(|m| {
                matches!(
                    m.kind,
                    MechanismKind::FloatingPlane { .. } | MechanismKind::TunnelFrame { .. }
                )
            })
            && self
                .engine
                .doc
                .mechanisms
                .iter()
                .any(|m| matches!(m.kind, MechanismKind::SideWall { .. }));
        let has_multi_style = !has_gable
            && self.engine.doc.mechanisms.iter().any(|m| {
                matches!(
                    m.kind,
                    MechanismKind::ParallelBox { .. }
                        | MechanismKind::ParallelTent { .. }
                        | MechanismKind::VFold { .. }
                        | MechanismKind::AsymmetricVFold { .. }
                )
            });
        let legend_text = if has_gable {
            "━ Schnitt  |  - - Bergfalz (rot)  |  -·- Talfalz (blau)  |  1L/1R: Grundkarte  |  FL/FR/RL/RR: Giebel an Wand"
        } else if has_cross_model {
            "━ Schnitt  |  - - Bergfalz (rot)  |  -·- Talfalz (blau)  |  1L/1R..NL/NR: Quer-Ebenen  |  Seitenprofil L/R"
        } else if has_multi_style {
            "━ Schnitt  |  - - Bergfalz (rot)  |  -·- Talfalz (blau)  |  Box-/Step-/Tent-/V-Fold  |  [auf #X] = Oberdeck"
        } else {
            "━ Schnitt  |  - - Bergfalz (rot)  |  -·- Talfalz (blau)  |  1L/1R hinten .. NL/NR vorne"
        };
        painter.text(
            legend_rect.left_center() + egui::vec2(8.0, 0.0),
            Align2::LEFT_CENTER,
            legend_text,
            FontId::proportional(10.5),
            text_col,
        );
    }
}

fn draw_dashed_segment(
    painter: &egui::Painter,
    a: Pos2,
    b: Pos2,
    pattern: &[f32],
    stroke: Stroke,
) {
    let delta = b - a;
    let total_len = delta.length();
    if total_len < 0.5 || pattern.is_empty() {
        return;
    }
    let dir = delta / total_len;
    let mut dist = 0.0_f32;
    let mut idx = 0usize;
    while dist < total_len {
        let seg_len = pattern[idx % pattern.len()].max(0.5);
        let next = (dist + seg_len).min(total_len);
        if idx % 2 == 0 {
            painter.line_segment([a + dir * dist, a + dir * next], stroke);
        }
        dist = next;
        idx += 1;
    }
}

fn poly_bbox(pts: &[Pos2]) -> Option<Rect> {
    let first = *pts.first()?;
    let mut r = Rect::from_min_max(first, first);
    for &p in &pts[1..] {
        r.extend_with(p);
    }
    Some(r)
}

impl eframe::App for PopCraftApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if !ctx.egui_wants_keyboard_input() {
            let (undo_key, redo_key, space_key, esc_key, del_key) = ctx.input(|i| {
                let cmd = i.modifiers.command;
                let shift = i.modifiers.shift;
                (
                    cmd && !shift && i.key_pressed(egui::Key::Z),
                    cmd && (i.key_pressed(egui::Key::Y)
                        || (shift && i.key_pressed(egui::Key::Z))),
                    i.key_pressed(egui::Key::Space),
                    i.key_pressed(egui::Key::Escape),
                    i.key_pressed(egui::Key::Delete),
                )
            });
            if undo_key {
                self.perform_undo();
            } else if redo_key {
                self.perform_redo();
            }
            if space_key {
                self.playing = !self.playing;
            }
            if esc_key {
                if self.cutout_editor.enabled {
                    self.cutout_editor.enabled = false;
                    self.cutout_editor.drag_target = None;
                    self.cutout_editor.drag_start_uv = None;
                    self.cutout_editor.drag_cur_uv = None;
                    self.status_msg = "Ausschnitt-Modus beendet.".to_string();
                } else {
                    self.selected = None;
                }
            }
            if del_key
                && let Some(id) = self.selected
            {
                self.engine.execute(Command::RemoveMechanism { id });
                self.selected = self.engine.doc.mechanisms.last().map(|m| m.id);
                self.textures_dirty = true;
                self.dirty = true;
                self.status_msg = format!("Mechanismus #{} entfernt.", id.0);
            }
        }

        if self.playing {
            let dt = f64::from(ctx.input(|i| i.predicted_dt)).clamp(0.0, 0.05);
            self.open_angle_deg += self.play_dir * 45.0 * dt;
            if self.open_angle_deg >= 180.0 {
                self.open_angle_deg = 180.0;
                self.play_dir = -1.0;
            } else if self.open_angle_deg <= 0.0 {
                self.open_angle_deg = 0.0;
                self.play_dir = 1.0;
            }
            ctx.request_repaint();
        }

        self.sync_gpu_textures(&ctx);

        egui::Panel::top("top_bar").show(ui, |ui| {
            self.draw_top_bar(ui, &ctx);
        });

        egui::Panel::bottom("status_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status_msg);
            });
        });

        egui::Panel::right("inspector")
            .default_size(300.0)
            .resizable(true)
            .show(ui, |ui| {
                self.draw_inspector(ui);
            });

        egui::CentralPanel::default().show(ui, |ui| {
            let avail = ui.available_rect_before_wrap();
            let half_w = avail.width() * 0.5;
            let left_rect = Rect::from_min_max(avail.min, Pos2::new(avail.min.x + half_w - 2.0, avail.max.y));
            let right_rect = Rect::from_min_max(Pos2::new(avail.min.x + half_w + 2.0, avail.min.y), avail.max);
            self.draw_3d_viewport(ui, left_rect);
            self.draw_2d_viewport(ui, right_rect);
        });
    }
}
