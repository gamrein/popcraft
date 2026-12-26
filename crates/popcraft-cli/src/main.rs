use popcraft_core::{CardSpec, Document, MechanismKind, Rgb, Severity};
use popcraft_io::{
    AutoPopupMode, AutoPopupOptions, BaseCardStyle, BorderStyle, LayeredPngOptions, OrthoView,
    detect_is_z_up, generate_popup_from_model, generate_popup_from_png_files, load_textured_model,
    load_textured_obj, write_contact_sheet_png, write_pdf, write_project, write_svg,
    write_textured_popup_pdf,
};
use popcraft_viewport::{Camera3D, render_3d_preview_svg};
use std::env;
use std::fs;
use std::path::Path;
use std::process;

fn ensure_dir(dir: &Path) {
    if !dir.as_os_str().is_empty()
        && let Err(err) = fs::create_dir_all(dir)
    {
        eprintln!("Kann Zielordner {} nicht erstellen: {err}", dir.display());
        process::exit(1);
    }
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

fn main() {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map_or("help", String::as_str);

    match cmd {
        "inspect" => run_inspect(),
        "export" => {
            let out = args.get(2).map_or("examples/stage_card.pdf", String::as_str);
            run_export(Path::new(out));
        }
        "preview" => {
            let angle: f64 = args
                .get(2)
                .and_then(|s| s.parse().ok())
                .unwrap_or(135.0);
            let out = args
                .get(3)
                .map_or("examples/stage_preview.svg", String::as_str);
            run_preview(angle, Path::new(out));
        }
        "bake" => {
            let Some(obj_arg) = args.get(2) else {
                eprintln!("Usage: popcraft-cli bake <model.obj> [output_dir=examples]");
                process::exit(1);
            };
            let out_dir = args.get(3).map_or("examples", String::as_str);
            run_bake(Path::new(obj_arg), Path::new(out_dir));
        }
        "import" => {
            let Some(model_arg) = args.get(2) else {
                eprintln!(
                    "Usage: popcraft-cli import <model.obj|model.glb|model.zip> [output_dir=examples/imported] [--mode auto|multi|slices|cross|house] [--layers 3] [--yaw 0..3] [--swap-yz|--auto-up] [--base top|meadow|neutral]"
                );
                process::exit(1);
            };
            run_import(Path::new(model_arg), &args[3..]);
        }
        "layer" => {
            if args.len() < 3 {
                eprintln!(
                    "Usage: popcraft-cli layer <hinten.png> [mitte.png vorne.png ...] [--out examples/layered] [--border edge|white|none] [--offset-mm 1.2] [--tunnel] [--no-bridge] [--no-cleanup]"
                );
                process::exit(1);
            }
            run_layer(&args[2..]);
        }
        _ => {
            println!("PopCraft CLI (180° Pop-Up Paper Engineering)");
            println!("Usage:");
            println!("  popcraft-cli inspect");
            println!("  popcraft-cli export <output.pdf|output.svg|output.popcraft>");
            println!("  popcraft-cli preview [angle_deg=135] [output.svg]");
            println!("  popcraft-cli bake <model.obj> [output_dir=examples]");
            println!(
                "  popcraft-cli import <model.obj|glb|zip> [output_dir] [--mode auto|multi|slices|cross|house] [--layers 3] [--yaw 0..3] [--swap-yz|--auto-up] [--base top|meadow|neutral]"
            );
            println!(
                "  popcraft-cli layer <hinten.png> [mitte.png vorne.png ...] [--out examples/layered] [--border edge|white|none] [--offset-mm 1.2] [--tunnel] [--no-bridge] [--no-cleanup]"
            );
        }
    }
}

fn run_inspect() {
    let doc = Document::sample_stage_card();
    println!("Titel: {}", doc.title);
    println!(
        "Karte: {:.1} x {:.1} mm (aufgeklappt {:.1} x {:.1} mm), Papierdicke {:.2} mm",
        doc.card.page_width_mm,
        doc.card.page_height_mm,
        doc.card.spread_width_mm(),
        doc.card.page_height_mm,
        doc.card.paper_thickness_mm
    );
    println!("Mechanismen ({}):", doc.mechanisms.len());
    for m in &doc.mechanisms {
        let parent_tag = m
            .parent
            .map_or_else(String::new, |p| format!(" [auf #{}]", p.0));
        println!("  #{} {}{} -> {:?}", m.id.0, m.name, parent_tag, m.kind);
    }
    let issues = doc.validate();
    if issues.is_empty() {
        println!("Validierung: OK (flach faltbar, kein Überstand)");
    } else {
        println!("Validierung ({} Hinweise):", issues.len());
        for i in issues {
            let tag = match i.severity {
                Severity::Warning => "WARNUNG",
                Severity::Error => "FEHLER",
            };
            println!("  [{tag}] {}", i.message);
        }
    }
    let collisions = doc.check_collisions();
    if collisions.is_empty() {
        println!("Kollisionsprüfung (10°–180°): OK (keine Durchdringung)");
    } else {
        println!("Kollisionsprüfung ({} Konflikte):", collisions.len());
        for c in collisions {
            println!("  [KOLLISION] {}", c.message);
        }
    }
}

fn run_export(path: &Path) {
    let doc = Document::sample_stage_card();
    if let Some(parent) = path.parent() {
        ensure_dir(parent);
    }
    let res = match path.extension().and_then(|e| e.to_str()) {
        Some("svg") => write_svg(&doc, path),
        Some("pdf") => write_pdf(&doc, path),
        Some("popcraft") => write_project(&doc, path),
        _ => {
            eprintln!(
                "Bitte .svg, .pdf oder .popcraft als Ziel angeben: {}",
                path.display()
            );
            process::exit(1);
        }
    };
    if let Err(err) = res {
        eprintln!("Export fehlgeschlagen: {err}");
        process::exit(1);
    }
    println!("Exportiert nach {}", path.display());
}

fn run_preview(angle_deg: f64, path: &Path) {
    let doc = Document::sample_stage_card();
    if let Some(parent) = path.parent() {
        ensure_dir(parent);
    }
    let svg = render_3d_preview_svg(&doc, angle_deg, 840.0, 540.0, Camera3D::default());
    if let Err(err) = fs::write(path, svg) {
        eprintln!("Preview konnte nicht gespeichert werden: {err}");
        process::exit(1);
    }
    println!(
        "3D-Vorschau ({angle_deg:.0}°) exportiert nach {}",
        path.display()
    );
}

fn run_bake(obj_path: &Path, out_dir: &Path) {
    ensure_dir(out_dir);
    let model = match load_textured_obj(obj_path) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("Fehler beim Laden von {}: {err}", obj_path.display());
            process::exit(1);
        }
    };
    let size = model.size();
    println!(
        "Geladen: {} Dreiecke, Textur {}x{} px, Größe ({:.3}, {:.3}, {:.3})",
        model.tris.len(),
        model.texture.width,
        model.texture.height,
        size.x,
        size.y,
        size.z
    );

    let sheet_path = out_dir.join("contact_sheet.png");
    if let Err(err) = write_contact_sheet_png(&model, &sheet_path) {
        eprintln!("Fehler beim Kontaktbogen: {err}");
        process::exit(1);
    }
    println!("Kontaktbogen gespeichert: {}", sheet_path.display());

    let pdf_path = out_dir.join("fairytale_house_popup.pdf");
    if let Err(err) = write_textured_popup_pdf(
        &model,
        "Märchenhaus (180° Pop-Up)",
        OrthoView::FrontPosZ,
        OrthoView::BackNegZ,
        OrthoView::LeftNegX,
        OrthoView::RightPosX,
        &pdf_path,
    ) {
        eprintln!("Fehler beim PDF-Bake: {err}");
        process::exit(1);
    }
    println!("Texturiertes Pop-Up-PDF gespeichert: {}", pdf_path.display());

    // Bake 6 crisp RGBA PNGs tightly cropped to the house body (no transparent side/top gaps)
    // and extract alpha-silhouette die-cut contours for front & back gables (chimney, roof eaves).
    let render_crop = |view: OrthoView, w: u32, h: u32, u0: f64, v0: f64, u1: f64, v1: f64| {
        popcraft_io::render_ortho_view(&model, view, w, h, 0.01, 0)
            .crop_to_opaque_bbox(0)
            .crop_uv(u0, v0, u1, v1)
    };
    let encode_b64 = |img: &popcraft_io::TextureImage| -> String {
        let png = popcraft_io::image_codec::encode_png(img);
        popcraft_io::image_codec::base64_encode(&png)
    };

    let mut img_front = render_crop(OrthoView::FrontPosZ, 512, 460, 0.14, 0.00, 0.86, 0.99);
    let img_back = render_crop(OrthoView::BackNegZ, 512, 460, 0.14, 0.00, 0.86, 0.99);
    let mut img_left = render_crop(OrthoView::LeftNegX, 460, 460, 0.16, 0.54, 0.84, 0.99);
    let mut img_right = render_crop(OrthoView::RightPosX, 460, 460, 0.16, 0.54, 0.84, 0.99);
    let img_roof_l = render_crop(OrthoView::RoofLeft, 480, 460, 0.18, 0.14, 0.82, 0.48);
    let img_roof_r = render_crop(OrthoView::RoofRight, 480, 460, 0.18, 0.14, 0.82, 0.48);

    // Extract outer silhouettes BEFORE punching transparent window openings
    let contour_front = popcraft_io::extract_alpha_contour(&img_front, 24, 2.2);
    let contour_back = popcraft_io::extract_alpha_contour(&img_back, 24, 2.2);
    println!(
        "Alpha-Silhouetten extrahiert: Front = {} Punkte, Rückseite = {} Punkte",
        contour_front.len(),
        contour_back.len()
    );

    // Register calibrated window cutouts + swing-open arched front door
    let cutouts = vec![
        popcraft_core::PanelCutout {
            slot: "house_front".to_string(),
            u0: 0.415,
            v0: 0.250,
            u1: 0.560,
            v1: 0.395,
            arched: true,
            hinged_left: false,
            label: "Giebelfenster".to_string(),
        },
        popcraft_core::PanelCutout {
            slot: "house_front".to_string(),
            u0: 0.195,
            v0: 0.640,
            u1: 0.325,
            v1: 0.762,
            arched: false,
            hinged_left: false,
            label: "Fenster L".to_string(),
        },
        popcraft_core::PanelCutout {
            slot: "house_front".to_string(),
            u0: 0.694,
            v0: 0.630,
            u1: 0.814,
            v1: 0.754,
            arched: false,
            hinged_left: false,
            label: "Fenster R".to_string(),
        },
        popcraft_core::PanelCutout {
            slot: "house_front".to_string(),
            u0: 0.405,
            v0: 0.605,
            u1: 0.595,
            v1: 0.935,
            arched: true,
            hinged_left: true,
            label: "Haustür".to_string(),
        },
        popcraft_core::PanelCutout {
            slot: "house_left".to_string(),
            u0: 0.262,
            v0: 0.192,
            u1: 0.556,
            v1: 0.478,
            arched: false,
            hinged_left: false,
            label: "Seitenfenster L".to_string(),
        },
        popcraft_core::PanelCutout {
            slot: "house_right".to_string(),
            u0: 0.440,
            v0: 0.192,
            u1: 0.735,
            v1: 0.478,
            arched: false,
            hinged_left: false,
            label: "Seitenfenster R".to_string(),
        },
    ];
    popcraft_io::punch_cutout_windows(&mut img_front, &cutouts, "house_front");
    popcraft_io::punch_cutout_windows(&mut img_left, &cutouts, "house_left");
    popcraft_io::punch_cutout_windows(&mut img_right, &cutouts, "house_right");

    let card = CardSpec::default();
    let img_garden = popcraft_io::bake_garden_spread_texture(
        card.spread_width_mm(),
        card.page_height_mm,
        66.0,
        54.0,
        116.0,
        640,
        448,
    );
    let img_interior = popcraft_io::bake_cozy_interior_texture(420, 240);

    let mut doc = Document::new("Märchenhaus 3D (180° Pop-Up)", card);
    doc.set_texture("garden_base", encode_b64(&img_garden));
    doc.set_base_texture("garden_base");
    doc.set_texture("house_front", encode_b64(&img_front));
    doc.set_texture("house_back", encode_b64(&img_back));
    doc.set_texture("house_left", encode_b64(&img_left));
    doc.set_texture("house_right", encode_b64(&img_right));
    doc.set_texture("house_roof_l", encode_b64(&img_roof_l));
    doc.set_texture("house_roof_r", encode_b64(&img_roof_r));
    doc.set_texture("house_interior", encode_b64(&img_interior));
    doc.set_contour("house_front", contour_front);
    doc.set_contour("house_back", contour_back);
    for cut in cutouts {
        doc.add_cutout(cut);
    }

    // Matched fairytale house proportions (100% flat inside A5 card:
    // half_w (33) + wall_h (36) + roof_slope (50.3) = 119.3 mm <= 148.5 mm)
    let house_id = doc.add_mechanism(
        "Märchenhaus (3D-Satteldach)",
        Rgb::new(236, 224, 198),
        MechanismKind::GableHouse {
            y_min: 54.0,
            y_max: 116.0,
            width: 66.0,
            wall_height: 36.0,
            roof_height: 38.0,
            eaves_overhang: 3.5,
        },
    );
    doc.set_mechanism_texture(house_id, "house");

    let proj_path = out_dir.join("fairytale_house.popcraft");
    if let Err(err) = write_project(&doc, &proj_path) {
        eprintln!("Fehler beim Speichern von {}: {err}", proj_path.display());
        process::exit(1);
    }
    let sheet_pdf_path = out_dir.join("fairytale_house_gable_1to1.pdf");
    if let Err(err) = write_pdf(&doc, &sheet_pdf_path) {
        eprintln!("Fehler beim 1:1-PDF: {err}");
        process::exit(1);
    }
    println!(
        "PopCraft-Projekt (3D-GableHouse + 6 Texturen) gespeichert: {}",
        proj_path.display()
    );
    println!(
        "1:1-Bastelvorlage (GableHouse PDF) gespeichert: {}",
        sheet_pdf_path.display()
    );
}

fn run_import(model_path: &Path, extra_args: &[String]) {
    let mut out_dir_str = "examples/imported".to_string();
    let mut mode = AutoPopupMode::Auto;
    let mut layers = 3usize;
    let mut yaw = 0u8;
    let mut swap_y_z = false;
    let mut auto_up = false;
    let mut base_style = BaseCardStyle::ModelTopDown;

    let mut i = 0usize;
    while i < extra_args.len() {
        let arg = extra_args[i].as_str();
        match arg {
            "--mode" => {
                let Some(val) = extra_args.get(i + 1) else {
                    eprintln!("Fehlender Wert für --mode (erlaubt: auto|multi|slices|cross|house)");
                    process::exit(1);
                };
                mode = match val.as_str() {
                    "auto" => AutoPopupMode::Auto,
                    "slices" => AutoPopupMode::DepthSlices { layers },
                    "cross" => AutoPopupMode::CrossSlices { layers },
                    "multi" => AutoPopupMode::MultiStyle,
                    "house" => AutoPopupMode::GableHouse,
                    other => {
                        eprintln!(
                            "Ungültiger Wert für --mode: '{other}' (erlaubt: auto|multi|slices|cross|house)"
                        );
                        process::exit(1);
                    }
                };
                i += 1;
            }
            "--layers" => {
                let Some(val) = extra_args.get(i + 1) else {
                    eprintln!("Fehlender Wert für --layers (erlaubt: 2..=5)");
                    process::exit(1);
                };
                let Ok(n) = val.parse::<usize>() else {
                    eprintln!("Ungültige Zahl für --layers: '{val}' (erlaubt: 2..=5)");
                    process::exit(1);
                };
                layers = n.clamp(2, 5);
                if matches!(mode, AutoPopupMode::DepthSlices { .. }) {
                    mode = AutoPopupMode::DepthSlices { layers };
                } else if matches!(mode, AutoPopupMode::CrossSlices { .. }) {
                    mode = AutoPopupMode::CrossSlices { layers };
                }
                i += 1;
            }
            "--yaw" => {
                let Some(val) = extra_args.get(i + 1) else {
                    eprintln!("Fehlender Wert für --yaw (erlaubt: 0..=3)");
                    process::exit(1);
                };
                let Ok(n) = val.parse::<u8>() else {
                    eprintln!("Ungültige Zahl für --yaw: '{val}' (erlaubt: 0..=3)");
                    process::exit(1);
                };
                yaw = n % 4;
                i += 1;
            }
            "--swap-yz" => {
                swap_y_z = true;
            }
            "--auto-up" => {
                auto_up = true;
            }
            "--base" => {
                let Some(val) = extra_args.get(i + 1) else {
                    eprintln!("Fehlender Wert für --base (erlaubt: top|meadow|neutral)");
                    process::exit(1);
                };
                base_style = match val.as_str() {
                    "top" => BaseCardStyle::ModelTopDown,
                    "meadow" => BaseCardStyle::StorybookMeadow,
                    "neutral" => BaseCardStyle::NeutralPaper,
                    other => {
                        eprintln!(
                            "Ungültiger Wert für --base: '{other}' (erlaubt: top|meadow|neutral)"
                        );
                        process::exit(1);
                    }
                };
                i += 1;
            }
            other if other.starts_with('-') => {
                eprintln!("Unbekannte Option: '{other}'");
                process::exit(1);
            }
            other => {
                out_dir_str = other.to_string();
            }
        }
        i += 1;
    }

    let model = match load_textured_model(model_path) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("Fehler beim Laden von {}: {err}", model_path.display());
            process::exit(1);
        }
    };
    if auto_up && !swap_y_z {
        swap_y_z = detect_is_z_up(&model);
        println!(
            "Auto-Up-Erkennung: {}",
            if swap_y_z {
                "Z-up erkannt -> Y/Z getauscht"
            } else {
                "Y-up erkannt -> unverändert"
            }
        );
    }
    let sz = model.size();
    println!(
        "Universell geladen: {} Dreiecke, {} Textur(en), Grösse ({:.3}, {:.3}, {:.3})",
        model.tris.len(),
        1 + model.extra_textures.len(),
        sz.x,
        sz.y,
        sz.z
    );

    let stem = model_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("popup");
    let opts = AutoPopupOptions {
        title: format!("{stem} (180° Pop-Up)"),
        mode,
        base_style,
        card: CardSpec::default(),
        yaw_quarters: yaw,
        swap_y_z,
        contour_epsilon_px: 2.2,
    };
    let res = generate_popup_from_model(&model, &opts);

    let out_dir = Path::new(&out_dir_str);
    ensure_dir(out_dir);

    let proj_path = out_dir.join(format!("{stem}.popcraft"));
    let pdf_path = out_dir.join(format!("{stem}_1to1.pdf"));
    let svg_path = out_dir.join(format!("{stem}_plotter.svg"));

    if let Err(err) = write_project(&res.doc, &proj_path) {
        eprintln!("Fehler beim Speichern von {}: {err}", proj_path.display());
        process::exit(1);
    }
    if let Err(err) = write_pdf(&res.doc, &pdf_path) {
        eprintln!("Fehler beim 1:1-PDF {}: {err}", pdf_path.display());
        process::exit(1);
    }
    if let Err(err) = write_svg(&res.doc, &svg_path) {
        eprintln!("Fehler beim SVG {}: {err}", svg_path.display());
        process::exit(1);
    }

    let issues = res.doc.validate();
    let collisions = res.doc.check_collisions();
    println!(
        "Modus: {} ({} Ebene(n)) | Validierung: {} Hinweise | Kollisionen: {}",
        mode_label_de(res.chosen_mode),
        res.layer_count,
        issues.len(),
        collisions.len()
    );
    for issue in &issues {
        let tag = match issue.severity {
            Severity::Warning => "WARNUNG",
            Severity::Error => "FEHLER",
        };
        println!("  [{tag}] #{}: {}", issue.mechanism_id.0, issue.message);
    }
    for col in &collisions {
        println!("  [KOLLISION] {}", col.message);
    }
    println!("Projekt gespeichert: {}", proj_path.display());
    println!("4-Seiten 1:1-PDF:    {}", pdf_path.display());
    println!("Plotter-SVG:         {}", svg_path.display());
}

fn run_layer(args: &[String]) {
    let mut paths: Vec<&Path> = Vec::new();
    let mut out_dir_str = "examples/layered".to_string();
    let mut border_style = BorderStyle::EdgeBleed;
    let mut offset_mm = 1.2_f64;
    let mut include_side_walls = false;
    let mut ground_bridge = true;
    let mut speckle_cleanup = true;

    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--out" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("Fehlender Wert für --out");
                    process::exit(1);
                };
                out_dir_str.clone_from(val);
                i += 1;
            }
            "--border" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("Fehlender Wert für --border (erlaubt: edge|white|none)");
                    process::exit(1);
                };
                border_style = match val.as_str() {
                    "edge" => BorderStyle::EdgeBleed,
                    "white" => BorderStyle::WhiteSticker,
                    "none" => BorderStyle::None,
                    other => {
                        eprintln!(
                            "Ungültiger Wert für --border: '{other}' (erlaubt: edge|white|none)"
                        );
                        process::exit(1);
                    }
                };
                i += 1;
            }
            "--offset-mm" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("Fehlender Wert für --offset-mm (z. B. 1.2)");
                    process::exit(1);
                };
                let Ok(v) = val.parse::<f64>() else {
                    eprintln!("Ungültige Zahl für --offset-mm: '{val}'");
                    process::exit(1);
                };
                offset_mm = v.clamp(0.0, 8.0);
                i += 1;
            }
            "--tunnel" => {
                include_side_walls = true;
            }
            "--no-bridge" => {
                ground_bridge = false;
            }
            "--no-cleanup" => {
                speckle_cleanup = false;
            }
            other if other.starts_with('-') => {
                eprintln!("Unbekannte Option: '{other}'");
                process::exit(1);
            }
            other => {
                paths.push(Path::new(other));
            }
        }
        i += 1;
    }

    if paths.is_empty() {
        eprintln!("Bitte mindestens eine PNG/BMP/PPM-Bilddatei angeben.");
        process::exit(1);
    }

    let title = if include_side_walls {
        "PopCraft Tunnel-Buch (180°)".to_string()
    } else {
        "PopCraft Ebenen-Karte (180°)".to_string()
    };
    let opts = LayeredPngOptions {
        title,
        border_style,
        offset_mm,
        speckle_cleanup,
        ground_bridge,
        include_side_walls,
        ..LayeredPngOptions::default()
    };
    let res = match generate_popup_from_png_files(&paths, &opts) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("Fehler beim PNG-Ebenen-Import: {err}");
            process::exit(1);
        }
    };

    let out_dir = Path::new(&out_dir_str);
    ensure_dir(out_dir);
    let proj_path = out_dir.join("layered_popup.popcraft");
    let pdf_path = out_dir.join("layered_popup_1to1.pdf");
    let svg_path = out_dir.join("layered_popup_plotter.svg");

    if let Err(err) = write_project(&res.doc, &proj_path) {
        eprintln!("Fehler beim Speichern von {}: {err}", proj_path.display());
        process::exit(1);
    }
    if let Err(err) = write_pdf(&res.doc, &pdf_path) {
        eprintln!("Fehler beim 1:1-PDF {}: {err}", pdf_path.display());
        process::exit(1);
    }
    if let Err(err) = write_svg(&res.doc, &svg_path) {
        eprintln!("Fehler beim SVG {}: {err}", svg_path.display());
        process::exit(1);
    }

    let border_label = match border_style {
        BorderStyle::EdgeBleed => "Edge-Bleed (kein weisser Rand)".to_string(),
        BorderStyle::WhiteSticker => format!("Weisser Sticker-Rand ({offset_mm:.1} mm)"),
        BorderStyle::None => "Direkt-Schnitt".to_string(),
    };
    let issues = res.doc.validate();
    let collisions = res.doc.check_collisions();
    println!(
        "PNG-Ebenen importiert: {} Ebene(n), {} Innen-Ausschnitt(e), {} Boden-Brücke(n), Rand: {} | Validierung: {} Hinweise | Kollisionen: {}",
        res.layer_count,
        res.hole_count,
        res.bridged_count,
        border_label,
        issues.len(),
        collisions.len()
    );
    for issue in &issues {
        let tag = match issue.severity {
            Severity::Warning => "WARNUNG",
            Severity::Error => "FEHLER",
        };
        println!("  [{tag}] #{}: {}", issue.mechanism_id.0, issue.message);
    }
    for col in &collisions {
        println!("  [KOLLISION] {}", col.message);
    }
    println!("Projekt gespeichert: {}", proj_path.display());
    println!("4-Seiten 1:1-PDF:    {}", pdf_path.display());
    println!("Plotter-SVG:         {}", svg_path.display());
}
