use popcraft_core::{Document, Severity};
use popcraft_io::{write_pdf, write_project, write_svg};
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
        _ => {
            println!("PopCraft CLI (180° Pop-Up Paper Engineering)");
            println!("Usage:");
            println!("  popcraft-cli inspect");
            println!("  popcraft-cli export <output.pdf|output.svg>");
            println!("  popcraft-cli preview [angle_deg=135] [output.svg]");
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
