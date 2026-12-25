//! Changes how loud the computer is.

use std::process::{Command, Stdio};

use dex_core::action::Loudness;

use crate::ActuationError;

/// What one step up or down changes, in percent. The keys on a keyboard take 16 steps.
const STEP: u8 = 12;

/// Changes the volume of whatever the computer plays through.
pub(crate) fn set_volume(to: Loudness) -> Result<(), ActuationError> {
    if !cfg!(target_os = "macos") {
        return Err(ActuationError::Input("Dex can't change the volume on this system".into()));
    }
    // It asks for no permission, unlike scripts that control other applications.
    let status = Command::new("/usr/bin/osascript")
        .args(["-e", &script(to)])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| ActuationError::Input(error.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        // Many displays and some interfaces have only a knob of their own.
        Err(ActuationError::Input("what plays the sound has no volume to change".into()))
    }
}

/// Only numbers go into it, never anything that somebody wrote.
fn script(to: Loudness) -> String {
    let now = "(output volume of (get volume settings))";
    match to {
        // Whoever wants it louder wants to hear something.
        Loudness::Up => {
            format!("set volume output volume ({now} + {STEP}) without output muted")
        }
        Loudness::Down => format!("set volume output volume ({now} - {STEP})"),
        Loudness::Mute => "set volume with output muted".to_owned(),
        Loudness::Unmute => "set volume without output muted".to_owned(),
        Loudness::Percent(percent) => {
            format!("set volume output volume {} without output muted", percent.min(100))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_volume_is_above_the_loudest() {
        assert_eq!(
            script(Loudness::Percent(255)),
            "set volume output volume 100 without output muted"
        );
        assert!(script(Loudness::Percent(30)).contains(" 30 "));
    }

    /// Compiles the scripts without running them.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_understands_every_script() {
        let place = tempfile::tempdir().unwrap();
        for to in
            [Loudness::Up, Loudness::Down, Loudness::Mute, Loudness::Unmute, Loudness::Percent(50)]
        {
            let status = Command::new("/usr/bin/osacompile")
                .arg("-o")
                .arg(place.path().join("volume.scpt"))
                .args(["-e", &script(to)])
                .status()
                .unwrap();
            assert!(status.success(), "{to:?}");
        }
    }
}
