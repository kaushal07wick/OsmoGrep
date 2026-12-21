//! A silent, bounded stream for the active tab. Pausing releases the decoder.
use image::{DynamicImage, RgbImage};
use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

pub(super) const FPS: usize = 8;
pub(super) struct Decoder {
    child: Child,
    frames: Receiver<DynamicImage>,
    pub playing: bool,
    due: Instant,
}

impl Decoder {
    pub fn start(path: &Path, tick: usize, playing: bool) -> Result<Self, String> {
        let mut command = Command::new("ffmpeg");
        command
            .current_dir(path.parent().ok_or("Invalid video path")?)
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-protocol_whitelist",
                "file",
                "-format_whitelist",
                "mov,matroska,avi",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-ss",
                &(tick as f64 / FPS as f64).to_string(),
                "-i",
            ])
            .arg(path)
            .args([
                "-map",
                "0:v:0",
                "-an",
                "-sn",
                "-dn",
                "-vf",
                &format!("fps={FPS}:round=up,scale='min(640,iw)':'min(480,ih)':force_original_aspect_ratio=decrease"),
            ]);
        if !playing {
            command.args(["-frames:v", "1"]);
        }
        command.args(["-f", "image2pipe", "-vcodec", "ppm", "pipe:1"]);
        let mut child = crate::sandbox::wrap(command)?
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Install FFmpeg for video previews")?;
        let mut pipe = BufReader::new(child.stdout.take().unwrap());
        let (send, frames) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            while let Some(frame) = read_frame(&mut pipe) {
                if send.send(frame).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            frames,
            playing,
            due: Instant::now(),
        })
    }

    pub fn poll(&mut self) -> Result<DynamicImage, TryRecvError> {
        if Instant::now() < self.due {
            return Err(TryRecvError::Empty);
        }
        let image = self.frames.try_recv()?;
        self.due = Instant::now() + Duration::from_millis(1000 / FPS as u64);
        Ok(image)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// FFmpeg's P6 header preserves the scaled aspect ratio without a separate probe.
fn read_frame(input: &mut impl BufRead) -> Option<DynamicImage> {
    let mut header = String::new();
    for _ in 0..3 {
        input.take(32).read_line(&mut header).ok()?;
    }
    let dimensions = header.strip_prefix("P6\n")?.strip_suffix("\n255\n")?;
    let (w, h) = dimensions.split_once(' ')?;
    let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
    if !(1..=640).contains(&w) || !(1..=480).contains(&h) {
        return None;
    }
    let mut rgb = RgbImage::new(w, h);
    input.read_exact(&mut rgb).ok()?;
    Some(rgb.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frames_are_bounded_and_consume_exactly_one_image() {
        let mut input = b"P6\n1 1\n255\nabcP6\n2 1\n255\n123456".as_slice();
        assert_eq!(read_frame(&mut input).unwrap().as_bytes(), b"abc");
        assert_eq!(read_frame(&mut input).unwrap().as_bytes(), b"123456");
        assert!(read_frame(&mut input).is_none());
        for invalid in ["P6\n641 1\n255\n", "P6\n0 1\n255\n", "P6\n1 1\n255\nab"] {
            assert!(read_frame(&mut invalid.as_bytes()).is_none());
        }
    }
}
