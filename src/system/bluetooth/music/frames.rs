//! Where the sound data of a music file can be taken up in its middle:
//! at the beginning of a frame. An MP3 or AAC file is a row of frames,
//! each with a header that says how long it is; a place counts as a
//! frame's beginning if the next header stands where it should.

/// A frame found in a file's bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Frame {
    /// Where it begins in the bytes looked at.
    pub at: usize,
    /// Its bytes, and for how many microseconds it sounds.
    pub len: usize,
    pub us: u32,
}

/// The first frame in `data` that is followed by another one; `codec`
/// as the chip is told (0 MP3, 1 AAC).
pub fn first(data: &[u8], codec: u8) -> Option<Frame> {
    let header = |at: usize| {
        let bytes = data.get(at..)?;
        if codec == 0 { mp3(bytes) } else { aac(bytes) }
    };
    (0..data.len()).find_map(|at| {
        let (len, us) = header(at)?;
        // The one after it runs at the same rate, so lasts as long.
        (header(at + len)?.1 == us).then_some(Frame { at, len, us })
    })
}

/// An MP3 frame's header (MPEG 1, 2 and 2.5, layer III): the frame's
/// bytes and microseconds.
fn mp3(bytes: &[u8]) -> Option<(usize, u32)> {
    const KBITS_1: [u32; 14] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const KBITS_2: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let &[0xFF, second, third, ..] = bytes else {
        return None;
    };
    if second & 0xE6 != 0xE2 {
        return None;
    }
    // Samples in a frame, and the rates' divider against MPEG 1.
    let (kbits, samples, divider) = match second >> 3 & 3 {
        3 => (KBITS_1, 1152, 1),
        2 => (KBITS_2, 576, 2),
        0 => (KBITS_2, 576, 4),
        _ => return None,
    };
    let kbits = *kbits.get((third >> 4).wrapping_sub(1) as usize)?;
    let rate = *[44100, 48000, 32000].get((third >> 2 & 3) as usize)? / divider;
    let padding = (third >> 1 & 1) as u32;
    Some(((samples / 8 * kbits * 1000 / rate + padding) as usize, samples * 1_000_000 / rate))
}

/// An AAC frame's header (ADTS): the frame's bytes and microseconds.
fn aac(bytes: &[u8]) -> Option<(usize, u32)> {
    const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
    let &[0xFF, second, third, fourth, fifth, sixth, seventh, ..] = bytes else {
        return None;
    };
    if second & 0xF6 != 0xF0 {
        return None;
    }
    let rate = *RATES.get((third >> 2 & 15) as usize)?;
    let len = (fourth as usize & 3) << 11 | (fifth as usize) << 3 | sixth as usize >> 5;
    let samples = 1024 * (seventh as u32 % 4 + 1);
    (len > 7).then_some((len, samples * 1_000_000 / rate))
}
