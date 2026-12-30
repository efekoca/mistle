//! Plasma's desktops.

use effects_core::{tr, tr_with};

use super::{Desk, Look, Shell, asking, dressing};
use crate::plasma;

pub struct Plasma;

fn evaluate(script: &str) -> Result<String, String> {
    plasma::evaluate(script)
        .map_err(|e| tr_with("Plasma couldn’t change the wallpaper. {0}", &[&e]))?
        .ok_or_else(|| tr("Winter Wallpaper needs the Plasma desktop.").into())
}

impl Shell for Plasma {
    fn desks(&self) -> Result<Vec<Desk>, String> {
        let answer = evaluate(&asking())?;
        serde_json::from_str(answer.trim()).map_err(|e| {
            tr_with(
                "Plasma’s answer about its desktops makes no sense. {0}",
                &[&e],
            )
        })
    }

    fn dress(&self, id: u32, look: &Look) -> Result<(), String> {
        match evaluate(&dressing(id, look))?.trim() {
            "" => Ok(()),
            said => Err(tr_with(
                "Plasma couldn’t change the wallpaper. {0}",
                &[&said],
            )),
        }
    }
}
