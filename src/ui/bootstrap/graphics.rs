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
        // The texture shifts all three channels equally. Encode one palette
        // index per pixel, with the original midpoint at 32 to include both edges.
        let base = if light {
            [220u8, 214, 199]
        } else {
            [37, 37, 33]
        };
        let palette: Vec<u8> = (0..64).flat_map(|i| base.map(|c| c - 32 + i)).collect();
        let grain: [i16; 256] = std::array::from_fn(|i| {
            let noise = (i as f64 / 255.0 - 0.5) * if light { 13.0 } else { 11.0 };
            (32.0 + noise).round() as i16
        });
        let mut pixels = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            let edge = if y == 0 {
                13
            } else if y == h - 1 {
                if light {
                    -23
                } else {
                    -12
                }
            } else if y < 3 {
                3
            } else if y > h - 4 {
                -3
            } else {
                0
            };
            for x in 0..w {
                let mut seed = (x + 1).wrapping_mul(374761393) ^ (y + 1).wrapping_mul(668265263);
                seed = (seed ^ (seed >> 13)).wrapping_mul(1274126177);
                let fibre = if ((((x as f64 + y as f64 * 0.24) / 3.0).floor() as u32 + 1)
                    .wrapping_mul(92837111)
                    ^ ((y / 7 + 1).wrapping_mul(689287499)))
                    % 59
                    == 0
                {
                    2
                } else {
                    0
                };
                let index = grain[(seed >> 24) as usize] + edge + fibre;
                debug_assert!((0..64).contains(&index));
                pixels.push(index as u8);
            }
        }
        let mut png = Vec::new();
        let mut encoder = crate::ui::art::png_encoder(&mut png, w, h, png::ColorType::Indexed);
        encoder.set_palette(palette);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&pixels))
            .map_err(|e| e.to_string())?;
        let id = std::process::id().wrapping_mul(128).wrapping_add(126);
        let header = format!("a=t,f=100,i={id},c={columns},r={rows},C=1,q=2");
        let sequence = crate::ui::art::kitty_chunks(&png, &header).collect::<String>();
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
