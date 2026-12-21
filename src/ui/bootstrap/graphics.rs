use super::{Bootstrap, Preview, Region};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Deserialize)]
pub(super) struct Mark {
    pub(super) dark: String,
    pub(super) light: String,
}
pub(super) fn marks() -> &'static BTreeMap<String, Mark> {
    static MARKS: OnceLock<BTreeMap<String, Mark>> = OnceLock::new();
    MARKS.get_or_init(|| {
        serde_json::from_str(include_str!("../../../terminal-ui/src/provider-marks.json"))
            .expect("compiled provider marks are valid JSON")
    })
}

impl Bootstrap {
    pub(in super::super) fn paper(
        &mut self,
        area: &Region,
        light: bool,
    ) -> Result<Preview, String> {
        let (columns, rows) = (area.width, area.height);
        let key = (columns, rows, light);
        if let Some((cached, png)) = &self.paper {
            if *cached == key {
                return Ok(Preview {
                    x: area.x,
                    y: area.y,
                    ..png.clone()
                });
            }
        }
        let (w, h) = (
            (u32::from(columns) * 16).clamp(1, 4096),
            (u32::from(rows) * 32).clamp(1, 512),
        );
        let mut rgb = vec![0; w as usize * h as usize * 3];
        let base = if light {
            [220.0, 214.0, 199.0]
        } else {
            [37.0, 37.0, 33.0]
        };
        for y in 0..h {
            for x in 0..w {
                let mut seed = (x + 1).wrapping_mul(374761393) ^ (y + 1).wrapping_mul(668265263);
                seed = (seed ^ (seed >> 13)).wrapping_mul(1274126177);
                let grain = ((seed >> 24) as f64 / 255.0 - 0.5) * if light { 13.0 } else { 11.0 };
                let fibre = if ((((x as f64 + y as f64 * 0.24) / 3.0).floor() as u32 + 1)
                    .wrapping_mul(92837111)
                    ^ ((y / 7 + 1).wrapping_mul(689287499)))
                    % 59
                    == 0
                {
                    2.0
                } else {
                    0.0
                };
                let edge = if y == 0 {
                    13.0
                } else if y == h - 1 {
                    if light {
                        -23.0
                    } else {
                        -12.0
                    }
                } else if y < 3 {
                    3.0
                } else if y > h - 4 {
                    -3.0
                } else {
                    0.0
                };
                let at = (y * w + x) as usize * 3;
                for c in 0..3 {
                    rgb[at + c] = (base[c] + grain + fibre + edge).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        let id = std::process::id().wrapping_mul(128).wrapping_add(126);
        let sequence =
            crate::ui::art::png_graphic(&rgb, w, h, id, columns, rows, png::ColorType::Rgb)?
                .replacen("a=T,", "a=t,", 1);
        let value = Preview {
            id,
            x: area.x,
            y: area.y,
            sequence: sequence.into(),
            placement: Some(format!(
                "\x1b_Ga=p,i={id},p=1,c={columns},r={rows},z=-1073741825,C=1,q=2;\x1b\\"
            )),
        };
        self.paper = Some((key, value.clone()));
        Ok(value)
    }
}
