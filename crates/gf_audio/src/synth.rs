//! Minimal deterministic 16-bit PCM WAV synthesizer for procedural SFX and loops.

use std::f32::consts::TAU;

/// Standard sample rate for synthesized clips.
pub const SYNTH_SAMPLE_RATE: u32 = 22_050;

/// Encodes mono 16-bit PCM `samples` into a valid RIFF/WAVE byte buffer.
#[must_use]
pub fn encode_wav_mono_16(sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_bytes = u32::try_from(samples.len().saturating_mul(2)).unwrap_or(u32::MAX);
    let riff_size = 36_u32.saturating_add(data_bytes);
    let byte_rate = sample_rate.saturating_mul(2);

    let mut out = Vec::with_capacity(44 + samples.len().saturating_mul(2));
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes()); // PCM fmt chunk size
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes()); // block align
    out.extend_from_slice(&16_u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Generates a short frequency-swept sine/triangle tone as a WAV byte buffer.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
pub fn synth_tone_wav(
    freq_start_hz: f32,
    freq_end_hz: f32,
    duration_secs: f32,
    amplitude: f32,
) -> Vec<u8> {
    let count = ((duration_secs.max(0.01)) * SYNTH_SAMPLE_RATE as f32) as usize;
    let mut samples = Vec::with_capacity(count);
    let mut phase = 0.0_f32;
    let amp = amplitude.clamp(0.0, 1.0) * f32::from(i16::MAX);
    for i in 0..count {
        let t = i as f32 / count.max(1) as f32;
        let freq = freq_start_hz + (freq_end_hz - freq_start_hz) * t;
        phase = (phase + TAU * freq / SYNTH_SAMPLE_RATE as f32) % TAU;
        let env = (1.0 - t) * (t * 20.0).min(1.0);
        let sample = (phase.sin() * amp * env).round() as i16;
        samples.push(sample);
    }
    encode_wav_mono_16(SYNTH_SAMPLE_RATE, &samples)
}

/// Generates a gentle looping arpeggio pad as a WAV byte buffer.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
pub fn synth_arpeggio_loop_wav(notes_hz: &[f32], note_secs: f32, amplitude: f32) -> Vec<u8> {
    let per_note = ((note_secs.max(0.05)) * SYNTH_SAMPLE_RATE as f32) as usize;
    let total = per_note * notes_hz.len().max(1);
    let mut samples = Vec::with_capacity(total);
    let amp = amplitude.clamp(0.0, 1.0) * f32::from(i16::MAX);
    let mut phase = 0.0_f32;

    for &freq in notes_hz {
        for i in 0..per_note {
            let t = i as f32 / per_note.max(1) as f32;
            phase = (phase + TAU * freq / SYNTH_SAMPLE_RATE as f32) % TAU;
            let env = (t * 16.0).min(1.0) * ((1.0 - t) * 8.0).min(1.0);
            let sample =
                ((phase.sin() * 0.7 + (phase * 2.0).sin() * 0.2) * amp * env).round() as i16;
            samples.push(sample);
        }
    }
    encode_wav_mono_16(SYNTH_SAMPLE_RATE, &samples)
}
