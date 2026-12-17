//! WirePlumber's wpctl resolves the default PipeWire sink. Pin the write to
//! its numeric node, checking the serial as PipeWire reuses node numbers.
use super::{OutputVolume, percent};
use std::process::Command;

fn wpctl(args: &[&str]) -> Option<String> {
    let output = Command::new("wpctl")
        .env("LC_ALL", "C")
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn sink() -> Option<(String, String, String)> {
    let info = wpctl(&["inspect", "@DEFAULT_AUDIO_SINK@"])?;
    let node = info
        .strip_prefix("id ")?
        .split_once(',')?
        .0
        .parse::<u32>()
        .ok()?
        .to_string();
    let property = |name: &str| {
        info.lines().find_map(|line| {
            let (key, value) = line.trim_start_matches([' ', '*']).split_once(" = ")?;
            (key == name).then(|| value.trim_matches('"'))
        })
    };
    let serial = property("object.serial")?;
    let name = property("device.profile.description")
        .or_else(|| property("node.description"))
        .unwrap_or("System output");
    Some((format!("pipewire:{node}:{serial}"), node, name.into()))
}

pub(super) fn read() -> Option<OutputVolume> {
    let (id, node, name) = sink()?;
    let text = wpctl(&["get-volume", &node])?;
    let level = text
        .strip_prefix("Volume: ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some(OutputVolume {
        id,
        name,
        percent: percent(level),
        muted: text.contains("[MUTED]"),
    })
}

pub(super) fn set(id: &str, level: u8) -> bool {
    let Some((current, node, _)) = sink() else {
        return false;
    };
    current == id
        && wpctl(&["set-volume", &node, &format!("{level}%")]).is_some()
        && (level == 0 || wpctl(&["set-mute", &node, "0"]).is_some())
}
