//! Plasma's desktops.

use super::{Desk, Look, Shell, asking, dressing};
use crate::plasma;

pub struct Plasma;

fn evaluate(script: &str) -> Result<String, String> {
    plasma::evaluate(script)
        .map_err(|e| format!("Plasma couldn’t change the wallpaper. {e}"))?
        .ok_or_else(|| "Winter Wallpaper needs the Plasma desktop.".into())
}

impl Shell for Plasma {
    fn desks(&self) -> Result<Vec<Desk>, String> {
        let answer = evaluate(&asking())?;
        serde_json::from_str(answer.trim())
            .map_err(|e| format!("Plasma’s answer about its desktops makes no sense. {e}"))
    }

    fn dress(&self, id: u32, look: &Look) -> Result<(), String> {
        match evaluate(&dressing(id, look))?.trim() {
            "" => Ok(()),
            said => Err(format!("Plasma couldn’t change the wallpaper. {said}")),
        }
    }
}
