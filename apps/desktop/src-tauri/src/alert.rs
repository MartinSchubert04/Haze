//! El aviso que suena al pedir confirmacion para borrar (el de Ethereon, approval.wav).
//!
//! Suena desde aca y no desde el WebView: todo lo que suena en Haze abre una sesion de audio
//! a su nombre y en el mezclador de volumen de Windows aparecia un segundo "Haze" al lado del
//! de la musica (mpv). Con `SND_SYSTEM` va por la de "Sonidos del sistema".

use std::sync::OnceLock;

const WAV: &[u8] = include_bytes!("../../src/assets/sounds/approval.wav");
/// Mas bajo que el original, como sonaba en el WebView.
const VOLUME: f32 = 0.6;

pub fn play() {
    static SOUND: OnceLock<Vec<u8>> = OnceLock::new();
    let wav = SOUND.get_or_init(|| quieter(WAV, VOLUME));
    #[cfg(windows)]
    unsafe {
        use windows::core::PCWSTR;
        use windows::Win32::Media::Audio::*;
        // Con SND_MEMORY el "nombre" es el puntero al wav, que vive mientras la app.
        let _ = PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_SYSTEM);
    }
    #[cfg(not(windows))]
    let _ = wav;
}

/// El wav con el volumen multiplicado por `gain`. Si no es PCM de 16 bits queda igual.
fn quieter(wav: &[u8], gain: f32) -> Vec<u8> {
    let mut out = wav.to_vec();
    if out.len() < 12 || &out[0..4] != b"RIFF" || &out[8..12] != b"WAVE" {
        return out;
    }
    let mut pcm16 = false;
    let mut at = 12;
    while at + 8 <= out.len() {
        let id = [out[at], out[at + 1], out[at + 2], out[at + 3]];
        let size = u32::from_le_bytes([out[at + 4], out[at + 5], out[at + 6], out[at + 7]]) as usize;
        let body = at + 8;
        let end = (body + size).min(out.len());
        match &id {
            b"fmt " if end - body >= 16 => {
                let format = u16::from_le_bytes([out[body], out[body + 1]]);
                let bits = u16::from_le_bytes([out[body + 14], out[body + 15]]);
                pcm16 = format == 1 && bits == 16;
            }
            b"data" if pcm16 => {
                for s in out[body..end].chunks_exact_mut(2) {
                    let v = i16::from_le_bytes([s[0], s[1]]) as f32 * gain;
                    s.copy_from_slice(&(v as i16).to_le_bytes());
                }
            }
            _ => {}
        }
        // Los chunks de tamaño impar llevan un byte de relleno.
        at = body + size + (size & 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_the_samples_and_keeps_the_header() {
        let out = quieter(WAV, 0.5);
        assert_eq!(out.len(), WAV.len());
        assert_eq!(out[..44], WAV[..44]);
        let loudest = |w: &[u8]| w[44..].chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs()).max().unwrap();
        let (before, after) = (loudest(WAV), loudest(&out));
        assert!(before > 1000);
        assert!(after.abs_diff(before / 2) <= 1, "{before} -> {after}");
    }

    #[test]
    fn leaves_other_files_alone() {
        assert_eq!(quieter(b"not a wav", 0.5), b"not a wav");
    }
}
