//! Keeps the speaker's own turns (voice.json `soak_record`), for the soak
//! test to replay: each one as a 16 kHz mono WAV with a JSON sidecar
//! (when, what was transcribed, by which model, its language, and an empty
//! `truth` to write what was really said). Only on this machine, never
//! sent anywhere; it stops once `max` turns are kept.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// The 16 kHz mono samples the transcriber took.
pub const RATE: u32 = 16_000;

pub struct Recorder {
    dir: PathBuf,
    max: usize,
    kept: Mutex<usize>,
}

/// The default folder: the voice's data folder, `soak` in it.
pub fn default_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = home.map(|home| home.join("Library/Application Support/roamgate/voice"));
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|dir| dir.join("roamgate").join("voice"));
    #[cfg(not(any(target_os = "macos", windows)))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|home| home.join(".local/share")))
        .map(|dir| dir.join("roamgate").join("voice"));
    base.map(|base| base.join("soak"))
}

fn kept_in(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "wav"))
                .count()
        })
        .unwrap_or(0)
}

/// 16-bit PCM WAV of `samples` (F32, -1..1).
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

impl Recorder {
    /// `max` turns at most in `dir` (those already there count).
    pub fn new(dir: PathBuf, max: usize) -> Self {
        let kept = kept_in(&dir);
        Self {
            dir,
            max,
            kept: Mutex::new(kept),
        }
    }

    pub fn full(&self) -> bool {
        *self.kept.lock().unwrap() >= self.max
    }

    /// Keeps one turn: `meta` goes into its sidecar, with `truth` empty.
    /// Returns the WAV's path, None once full or when it cannot be written.
    pub fn keep(&self, samples: &[f32], meta: Value) -> Option<PathBuf> {
        if samples.is_empty() {
            return None;
        }
        let mut kept = self.kept.lock().unwrap();
        if *kept >= self.max {
            return None;
        }
        std::fs::create_dir_all(&self.dir).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700));
        }
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|time| time.as_millis())
            .unwrap_or(0);
        let stem = format!("{ms}-{:03}", *kept + 1);
        let audio = self.dir.join(format!("{stem}.wav"));
        std::fs::write(&audio, wav(samples)).ok()?;
        let mut sidecar = meta;
        sidecar["at_ms"] = json!(ms);
        sidecar["seconds"] = json!(samples.len() as f64 / f64::from(RATE));
        sidecar["truth"] = json!("");
        let text = serde_json::to_string_pretty(&sidecar).ok()?;
        std::fs::write(self.dir.join(format!("{stem}.json")), text).ok()?;
        *kept += 1;
        if *kept == self.max {
            eprintln!(
                "[voice] soak: {} turns kept in {}, recording stops",
                self.max,
                self.dir.display()
            );
        }
        Some(audio)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_is_16_bit_mono_16_khz() {
        let bytes = wav(&[0.0, 1.0, -1.0]);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 1);
        assert_eq!(
            u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
            RATE
        );
        assert_eq!(bytes.len(), 44 + 6);
        assert_eq!(i16::from_le_bytes([bytes[46], bytes[47]]), i16::MAX);
    }

    #[test]
    fn it_stops_at_max_counting_what_is_already_there() {
        let dir = std::env::temp_dir().join(format!("soak-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old.wav"), b"x").unwrap();
        let recorder = Recorder::new(dir.clone(), 3);
        assert!(recorder.keep(&[0.1; 160], json!({"text": "un"})).is_some());
        assert!(recorder.keep(&[], json!({"text": "rien"})).is_none());
        assert!(recorder.keep(&[0.1; 160], json!({"text": "deux"})).is_some());
        assert!(recorder.full());
        assert!(recorder.keep(&[0.1; 160], json!({"text": "trois"})).is_none());
        let sidecars: Vec<Value> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
            .map(|entry| serde_json::from_slice(&std::fs::read(entry.path()).unwrap()).unwrap())
            .collect();
        assert_eq!(sidecars.len(), 2);
        assert!(sidecars.iter().all(|sidecar| sidecar["truth"] == ""));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
