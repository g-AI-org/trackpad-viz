#[cfg(target_os = "linux")]
mod evdev;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod gpu;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod wayland;

use trackpad_viz::{cli, font, model, state, ui};

fn main() {
    let outcome = match cli::parse_args(std::env::args().skip(1)) {
        Ok(outcome) => outcome,
        Err(err) => {
            eprintln!("error: {err}\n\n{}", cli::usage());
            std::process::exit(2);
        }
    };

    match outcome {
        cli::ParseOutcome::Help => {
            println!("{}", cli::usage());
        }
        cli::ParseOutcome::Run(cfg) => {
            #[cfg(target_os = "linux")]
            {
                if let Err(err) = wayland::run(cfg) {
                    eprintln!("trackpad-viz: {err}");
                    std::process::exit(1);
                }
            }
            #[cfg(target_os = "macos")]
            {
                if let Err(err) = macos::run(cfg) {
                    eprintln!("trackpad-viz: {err}");
                    std::process::exit(1);
                }
            }
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            {
                let _ = (
                    cfg,
                    font::ATLAS_W,
                    model::SLOT_COLORS,
                    state::EV_ABS,
                    ui::Settings::default(),
                );
                eprintln!("trackpad-viz currently supports Linux (Wayland/evdev) and macOS.");
                std::process::exit(1);
            }
        }
    }
}
