use std::path::PathBuf;

use crate::model::BarPlacement;
use crate::ui::{LabelMode, OpenPanel, ThemeMode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub device: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub demo: Option<bool>,
    pub smoke_test: bool,
    pub allow_software_renderer: bool,
    pub dump_frame: Option<PathBuf>,
    pub record_demo_dir: Option<PathBuf>,
    pub record_frames: u32,
    pub record_fps: u32,
    pub show_trails: Option<bool>,
    pub show_grid: Option<bool>,
    pub bar_placement: Option<BarPlacement>,
    pub theme: Option<ThemeMode>,
    pub labels: Option<LabelMode>,
    pub open_panel: OpenPanel,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            device: None,
            width: 920,
            height: 600,
            demo: None,
            smoke_test: false,
            allow_software_renderer: false,
            dump_frame: None,
            record_demo_dir: None,
            record_frames: 180,
            record_fps: 30,
            show_trails: None,
            show_grid: None,
            bar_placement: None,
            theme: None,
            labels: None,
            open_panel: OpenPanel::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseOutcome {
    Run(Config),
    Help,
}

pub fn usage() -> &'static str {
    "\
trackpad-viz — GPU-accelerated multi-touch trackpad finger visualizer

USAGE:
    trackpad-viz [OPTIONS]

OPTIONS:
    -d, --device <PATH>          evdev device path (default: auto-detect touchpad)
        --width <PX>             initial window width in pixels (default: 920)
        --height <PX>            initial window height in pixels (default: 600)
        --bar <auto|left|top>    override toolbar placement (default: saved or auto)
        --theme <dark|light>     override UI theme (default: saved or dark)
        --labels <off|id|mm>     override finger labels (default: saved or id)
        --demo                   simulate animated multi-touch fingers
        --no-trails              start with finger motion trails hidden
        --no-grid                start with 10 mm trackpad grid hidden
        --open-panel <help|settings>
                                 open anchored panel at launch (useful for screenshots)
        --smoke-test             run short live GPU self-test and exit
        --dump-frame <PATH>      save rendered smoke-test frame as P6 PPM
        --record-demo <DIR>      render seamless looping 5-finger PPM sequence and exit
        --record-frames <N>      frame count for --record-demo (default: 180)
        --record-fps <FPS>       frame rate for --record-demo (default: 30)
        --allow-software-renderer
                                 allow CPU software GL renderer (disabled by default)
    -h, --help                   show this help text

SHORTCUTS:
    Esc / Q   close open panel or quit
    ?         toggle help popover
    ,         toggle settings panel
    T         toggle motion trails
    G         toggle millimeter grid
    C         clear trails
    D         toggle demo fingers
    F         toggle fullscreen"
}

pub fn parse_args<I, S>(args: I) -> Result<ParseOutcome, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut cfg = Config::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let arg = arg.as_ref();
        match arg {
            "-h" | "--help" => return Ok(ParseOutcome::Help),
            "-d" | "--device" => {
                let value = iter
                    .next()
                    .ok_or_else(|| format!("missing path after {arg}"))?;
                cfg.device = Some(PathBuf::from(value.as_ref()));
            }
            "--width" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing integer after --width".to_string())?;
                let px: u32 = value
                    .as_ref()
                    .parse()
                    .map_err(|_| format!("invalid --width value: {}", value.as_ref()))?;
                if !(240..=4096).contains(&px) {
                    return Err(format!("--width must be between 240 and 4096 (got {px})"));
                }
                cfg.width = px;
            }
            "--height" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing integer after --height".to_string())?;
                let px: u32 = value
                    .as_ref()
                    .parse()
                    .map_err(|_| format!("invalid --height value: {}", value.as_ref()))?;
                if !(200..=4096).contains(&px) {
                    return Err(format!("--height must be between 200 and 4096 (got {px})"));
                }
                cfg.height = px;
            }
            "--bar" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing value after --bar".to_string())?;
                cfg.bar_placement = Some(match value.as_ref() {
                    "auto" => BarPlacement::Auto,
                    "left" => BarPlacement::Left,
                    "top" => BarPlacement::Top,
                    other => return Err(format!("invalid --bar value: {other}")),
                });
            }
            "--theme" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing value after --theme".to_string())?;
                cfg.theme = Some(match value.as_ref() {
                    "dark" => ThemeMode::Dark,
                    "light" => ThemeMode::Light,
                    other => return Err(format!("invalid --theme value: {other}")),
                });
            }
            "--labels" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing value after --labels".to_string())?;
                cfg.labels = Some(match value.as_ref() {
                    "off" => LabelMode::Off,
                    "id" => LabelMode::Id,
                    "mm" => LabelMode::Coords,
                    other => return Err(format!("invalid --labels value: {other}")),
                });
            }
            "--open-panel" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing value after --open-panel".to_string())?;
                cfg.open_panel = match value.as_ref() {
                    "none" => OpenPanel::None,
                    "help" => OpenPanel::Help,
                    "settings" => OpenPanel::Settings,
                    other => return Err(format!("invalid --open-panel value: {other}")),
                };
            }
            "--demo" => cfg.demo = Some(true),
            "--smoke-test" => cfg.smoke_test = true,
            "--dump-frame" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing path after --dump-frame".to_string())?;
                cfg.dump_frame = Some(PathBuf::from(value.as_ref()));
            }
            "--record-demo" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing directory after --record-demo".to_string())?;
                cfg.record_demo_dir = Some(PathBuf::from(value.as_ref()));
            }
            "--record-frames" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing integer after --record-frames".to_string())?;
                let n: u32 = value
                    .as_ref()
                    .parse()
                    .map_err(|_| format!("invalid --record-frames value: {}", value.as_ref()))?;
                if !(1..=1800).contains(&n) {
                    return Err(format!("--record-frames must be between 1 and 1800 (got {n})"));
                }
                cfg.record_frames = n;
            }
            "--record-fps" => {
                let value = iter
                    .next()
                    .ok_or_else(|| "missing integer after --record-fps".to_string())?;
                let n: u32 = value
                    .as_ref()
                    .parse()
                    .map_err(|_| format!("invalid --record-fps value: {}", value.as_ref()))?;
                if !(1..=120).contains(&n) {
                    return Err(format!("--record-fps must be between 1 and 120 (got {n})"));
                }
                cfg.record_fps = n;
            }
            "--allow-software-renderer" => cfg.allow_software_renderer = true,
            "--no-trails" => cfg.show_trails = Some(false),
            "--no-grid" => cfg.show_grid = Some(false),
            psn if psn.starts_with("-psn_") => {}
            _ => return Err(format!("unknown argument: {arg}")),
        }
    }
    Ok(ParseOutcome::Run(cfg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults_and_flags() {
        assert_eq!(
            parse_args::<[&str; 0], _>([]),
            Ok(ParseOutcome::Run(Config::default()))
        );
        assert_eq!(parse_args(["--help"]), Ok(ParseOutcome::Help));

        let parsed = parse_args([
            "-d",
            "/dev/input/event8",
            "--width",
            "1024",
            "--height",
            "640",
            "--bar",
            "top",
            "--theme",
            "light",
            "--labels",
            "mm",
            "--open-panel",
            "settings",
            "--demo",
            "--no-trails",
            "--no-grid",
        ])
        .unwrap();
        match parsed {
            ParseOutcome::Run(cfg) => {
                assert_eq!(cfg.device, Some(PathBuf::from("/dev/input/event8")));
                assert_eq!(cfg.width, 1024);
                assert_eq!(cfg.height, 640);
                assert_eq!(cfg.bar_placement, Some(BarPlacement::Top));
                assert_eq!(cfg.theme, Some(ThemeMode::Light));
                assert_eq!(cfg.labels, Some(LabelMode::Coords));
                assert_eq!(cfg.open_panel, OpenPanel::Settings);
                assert_eq!(cfg.demo, Some(true));
                assert_eq!(cfg.show_trails, Some(false));
                assert_eq!(cfg.show_grid, Some(false));
            }
            ParseOutcome::Help => panic!("unexpected help"),
        }
    }

    #[test]
    fn ignores_macos_launchservices_psn_arg() {
        assert_eq!(
            parse_args(["-psn_0_123456"]),
            Ok(ParseOutcome::Run(Config::default()))
        );
    }

    #[test]
    fn rejects_invalid_arguments() {
        assert!(parse_args(["--width", "50"]).is_err());
        assert!(parse_args(["--bar", "right"]).is_err());
        assert!(parse_args(["--device"]).is_err());
        assert!(parse_args(["--nope"]).is_err());
    }
}
