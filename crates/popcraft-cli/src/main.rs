use popcraft_core::{CardSpec, Document, MechanismKind, Rgb, Severity};
use popcraft_io::{
    OrthoView, load_textured_obj, write_contact_sheet_png, write_pdf, write_project, write_svg,
    write_textured_popup_pdf,
};
use popcraft_viewport::{Camera3D, render_3d_preview_svg};
use std::env;
use std::fs;
use std::path::Path;
use std::process;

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
        _ => {
            println!("PopCraft CLI (180° Pop-Up Paper Engineering)");
            println!("Usage:");
            println!("  popcraft-cli inspect");
            println!("  popcraft-cli export <output.pdf|output.svg|output.popcraft>");
            println!("  popcraft-cli preview [angle_deg=135] [output.svg]");
            println!("  popcraft-cli bake <model.obj> [output_dir=examples]");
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
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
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
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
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
    let _ = fs::create_dir_all(out_dir);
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

    let img_front = render_crop(OrthoView::FrontPosZ, 512, 460, 0.14, 0.00, 0.86, 0.99);
    let img_back = render_crop(OrthoView::BackNegZ, 512, 460, 0.14, 0.00, 0.86, 0.99);
    let img_left = render_crop(OrthoView::LeftNegX, 460, 460, 0.16, 0.54, 0.84, 0.99);
    let img_right = render_crop(OrthoView::RightPosX, 460, 460, 0.16, 0.54, 0.84, 0.99);
    let img_roof_l = render_crop(OrthoView::RoofLeft, 480, 460, 0.18, 0.14, 0.82, 0.48);
    let img_roof_r = render_crop(OrthoView::RoofRight, 480, 460, 0.18, 0.14, 0.82, 0.48);

    let contour_front = popcraft_io::extract_alpha_contour(&img_front, 24, 2.2);
    let contour_back = popcraft_io::extract_alpha_contour(&img_back, 24, 2.2);
    println!(
        "Alpha-Silhouetten extrahiert: Front = {} Punkte, Rückseite = {} Punkte",
        contour_front.len(),
        contour_back.len()
    );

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

    let mut doc = Document::new("Märchenhaus 3D (180° Pop-Up)", card);
    doc.set_texture("garden_base", encode_b64(&img_garden));
    doc.set_base_texture("garden_base");
    doc.set_texture("house_front", encode_b64(&img_front));
    doc.set_texture("house_back", encode_b64(&img_back));
    doc.set_texture("house_left", encode_b64(&img_left));
    doc.set_texture("house_right", encode_b64(&img_right));
    doc.set_texture("house_roof_l", encode_b64(&img_roof_l));
    doc.set_texture("house_roof_r", encode_b64(&img_roof_r));
    doc.set_contour("house_front", contour_front);
    doc.set_contour("house_back", contour_back);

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
