use popcraft_core::{CardSpec, Document, MechanismKind, Rgb, Severity, SilhouetteKind};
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

    // Bake compact crisp RGBA PNGs (transparent background) and embed directly into .popcraft
    let bake_tex = |view: OrthoView, w: u32, h: u32| -> String {
        let png = popcraft_io::image_codec::encode_png(&popcraft_io::render_ortho_view(
            &model, view, w, h, 0.03, 0,
        ));
        popcraft_io::image_codec::base64_encode(&png)
    };

    let mut doc = Document::new("Märchenhaus (180° Pop-Up)", CardSpec::default());
    doc.set_texture("front", bake_tex(OrthoView::FrontPosZ, 384, 336));
    doc.set_texture("back", bake_tex(OrthoView::BackNegZ, 384, 336));
    doc.set_texture("left", bake_tex(OrthoView::LeftNegX, 320, 336));
    doc.set_texture("right", bake_tex(OrthoView::RightPosX, 320, 336));

    let house_w = 104.0;
    let half_w = house_w * 0.5; // 52 mm
    let house_h = 88.0; // 52 + 88 = 140 mm <= 148.5 mm (fits flat inside A5 card!)
    let y_front = 42.0;
    let y_back = 120.0;

    let front_id = doc.add_mechanism(
        "Märchenhaus (Vorn)",
        Rgb::new(236, 224, 198),
        MechanismKind::FloatingPlane {
            y_origin: y_front,
            width: house_w,
            height: house_h,
            depth: 28.0,
            silhouette: SilhouetteKind::Rect,
        },
    );
    doc.set_mechanism_texture(front_id, "front");

    let back_id = doc.add_mechanism(
        "Märchenhaus (Hinten)",
        Rgb::new(224, 210, 184),
        MechanismKind::FloatingPlane {
            y_origin: y_back,
            width: house_w,
            height: house_h,
            depth: 28.0,
            silhouette: SilhouetteKind::Rect,
        },
    );
    doc.set_mechanism_texture(back_id, "back");

    let left_id = doc.add_mechanism(
        "Seitenwand Links",
        Rgb::new(210, 196, 170),
        MechanismKind::SideWall {
            is_right: false,
            x_offset: half_w,
            y_min: y_front,
            y_max: y_back,
            height: house_h,
        },
    );
    doc.set_mechanism_texture(left_id, "left");

    let right_id = doc.add_mechanism(
        "Seitenwand Rechts",
        Rgb::new(210, 196, 170),
        MechanismKind::SideWall {
            is_right: true,
            x_offset: half_w,
            y_min: y_front,
            y_max: y_back,
            height: house_h,
        },
    );
    doc.set_mechanism_texture(right_id, "right");

    let proj_path = out_dir.join("fairytale_house.popcraft");
    if let Err(err) = write_project(&doc, &proj_path) {
        eprintln!("Fehler beim Speichern von {}: {err}", proj_path.display());
        process::exit(1);
    }
    println!(
        "PopCraft-Projekt (4 Wände inkl. eingebetteter Texturen) gespeichert: {}",
        proj_path.display()
    );
}
