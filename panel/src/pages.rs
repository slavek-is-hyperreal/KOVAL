//! The THTML page, written next to OxiTerm's other pages.

use std::path::Path;

const PANEL: &str = include_str!("../pages/panel.thtml");

pub fn write_to(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("panel.thtml"), PANEL)
}
