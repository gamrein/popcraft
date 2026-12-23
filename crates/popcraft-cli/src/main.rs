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

    // Build matched editable 180° PopCraft project from the model's proportions
    let mut doc = Document::new("Märchenhaus (180° Pop-Up)", CardSpec::default());
    let aspect_h = (size.y / size.x.max(1e-3)).clamp(0.5, 1.5);
    let aspect_d = (size.z / size.x.max(1e-3)).clamp(0.4, 1.2);
    let house_w = 88.0;
    let house_h = (house_w * aspect_h).round().clamp(48.0, 96.0);
    let house_d = (house_w * 0.4 * aspect_d).round().clamp(24.0, 52.0);
    let body_id = doc.add_mechanism(
        "Märchenhaus-Körper",
        Rgb::new(236, 224, 198),
        MechanismKind::ParallelBox {
            y_min: 52.0,
            y_max: 52.0 + house_w,
            depth: house_d,
            height: house_h * 0.62,
        },
    );
    doc.add_child_mechanism(
        "Satteldach (Rot)",
        Rgb::new(204, 48, 42),
        Some(body_id),
        MechanismKind::ParallelTent {
            y_min: 56.0,
            y_max: 48.0 + house_w,
            base_offset: house_d * 0.72,
            panel_len: house_d * 1.15,
        },
    );
    doc.add_mechanism(
        "Hausfassade (Vorn)",
        Rgb::new(214, 166, 86),
        MechanismKind::FloatingPlane {
            y_origin: 36.0,
            width: 96.0,
            height: 78.0,
            depth: 22.0,
            silhouette: SilhouetteKind::Gable,
        },
    );
    doc.add_mechanism(
        "Baum links",
        Rgb::new(76, 146, 78),
        MechanismKind::FloatingPlane {
            y_origin: 24.0,
            width: 44.0,
            height: 52.0,
            depth: 14.0,
            silhouette: SilhouetteKind::Pine,
        },
    );

    let proj_path = out_dir.join("fairytale_house.popcraft");
    if let Err(err) = write_project(&doc, &proj_path) {
        eprintln!("Fehler beim Speichern von {}: {err}", proj_path.display());
        process::exit(1);
    }
    println!("PopCraft-Projekt gespeichert: {}", proj_path.display());
}
