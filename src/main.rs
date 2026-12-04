// Release builds on Windows are GUI programs (no console window pops up).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod canvas;
mod examples;
mod layout;
mod model;
mod prefs;
mod puml;
mod render;
mod ui;
mod validate;

use adw::prelude::*;
use gtk::{gio, glib};

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();

    // Headless helpers (no window needed):
    //   relatangle --export <project.uml.json> <diagram-index> <out.png|svg|puml> [--light]
    //   relatangle --export-examples <dir> [--light]
    if args.len() >= 2 && args[1] == "--check-examples" {
        let p = ui::examples_project();
        let mut bad = 0;
        for d in &p.diagrams {
            for i in validate::check(d) {
                bad += 1;
                println!("{} [{:?}] {:?}: {}", d.name, i.severity, i.target, i.msg);
            }
        }
        println!("{} issue(s)", bad);
        return glib::ExitCode::SUCCESS;
    }
    if args.len() >= 3 && args[1] == "--bench" {
        let idx = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
        return match ui::bench(std::path::Path::new(&args[2]), idx) {
            Ok(_) => glib::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: {}", e);
                glib::ExitCode::FAILURE
            }
        };
    }
    if args.len() >= 2 && args[1].starts_with("--export") {
        let dark = !args.iter().any(|a| a == "--light");
        let res = if args[1] == "--export-examples" && args.len() >= 3 {
            let dir = std::path::Path::new(&args[2]);
            let _ = std::fs::create_dir_all(dir);
            let mut p = ui::examples_project();
            let n = p.diagrams.len();
            (0..n)
                .map(|i| {
                    let slug = p.diagrams[i].name.to_lowercase().replace(' ', "-");
                    ui::export_headless(&mut p, i, &dir.join(format!("{:02}-{}.png", i + 1, slug)), dark)
                        .and_then(|_| ui::export_headless(&mut p, i, &dir.join(format!("{:02}-{}.puml", i + 1, slug)), dark))
                })
                .collect::<Result<Vec<_>, _>>()
                .and_then(|_| {
                    std::fs::write(dir.join("all-diagrams.uml.json"), serde_json::to_string_pretty(&p).unwrap())
                        .map_err(|e| e.to_string())
                })
        } else if args[1] == "--export" && args.len() >= 5 {
            std::fs::read_to_string(&args[2])
                .map_err(|e| e.to_string())
                .and_then(|s| serde_json::from_str::<model::Project>(&s).map_err(|e| e.to_string()))
                .and_then(|mut p| {
                    let i: usize = args[3].parse().map_err(|_| "bad index".to_string())?;
                    ui::export_headless(&mut p, i, std::path::Path::new(&args[4]), dark)
                })
        } else {
            Err("usage: relatangle --export <project> <index> <out> | --export-examples <dir>".into())
        };
        return match res {
            Ok(_) => glib::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: {}", e);
                glib::ExitCode::FAILURE
            }
        };
    }

    // GPU rendering is opt-in (Layout settings): unless it is enabled, or the user picked a
    // renderer with GSK_RENDERER themselves, GTK draws in software with Cairo.
    if !prefs::Layout::load().gpu_rendering && std::env::var_os("GSK_RENDERER").is_none() {
        std::env::set_var("GSK_RENDERER", "cairo");
    }

    let app = adw::Application::builder()
        .application_id(ui::APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.connect_activate(|a| ui::build(a, None));
    app.connect_open(|a, files, _| ui::build(a, files.first().and_then(|f| f.path())));
    app.run()
}
