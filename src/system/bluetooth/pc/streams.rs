//! Music and sounds on their way to headphones, as the PC's side sees
//! them: the Bluetooth chip asks for their next piece on the same link
//! the PC's packets come over. Whoever reads that link has to hand
//! these packets on at once, also in the middle of sending a file to
//! the PC; music left without an answer breaks off.

use core::fmt::Write;

use crate::drivers::cypress::{self, Link};
use crate::log::Log;
use crate::system::bluetooth::music::Music;
use crate::system::bluetooth::tone::Tone;
use crate::system::storage::Partition;

/// The two players, and the volume the file that came with the watch
/// is on.
pub(super) struct Streams<'a> {
    pub music: &'a mut Music,
    pub tone: &'a mut Tone,
    pub image: Partition,
}

/// The beginning of a packet's payload, kept so that the link is free
/// for the answer.
pub(super) type Start = ([u8; 8], usize);

impl Streams<'_> {
    /// If the packet is one for the music or a sound: its number and
    /// the beginning of its payload.
    pub(super) fn theirs(&self, packet: &cypress::Packet<'_>) -> Option<(u16, Start)> {
        let streaming = self.tone.playing() || self.music.active();
        let theirs = matches!(
            packet.opcode,
            cypress::EVT_AUDIO_DATA_REQUEST | cypress::EVT_AUDIO_PLAYED_OUT | cypress::EVT_AUDIO_STARTED | cypress::EVT_AUDIO_ENDED | cypress::EVT_AUDIO_FILE_ERROR | cypress::EVT_AUDIO_DROP_ASKED | cypress::EVT_BUTTON_PLAY | cypress::EVT_BUTTON_PAUSE | cypress::EVT_BUTTON_NEXT | cypress::EVT_BUTTON_PREVIOUS
        ) || (packet.opcode == cypress::EVT_AUDIO_STATUS && packet.payload == [0] && streaming);
        theirs.then(|| {
            let mut start = [0u8; 8];
            let n = packet.payload.len().min(start.len());
            start[..n].copy_from_slice(&packet.payload[..n]);
            (packet.opcode, (start, n))
        })
    }

    /// Answer such a packet with the link. The music comes first; what
    /// neither takes is only logged.
    pub(super) async fn take(&mut self, opcode: u16, (start, n): Start, link: &mut Link, log: &mut Log) {
        let taken = match crate::system::storage::files() {
            Some(files) => self.music.event(opcode, &start[..n], link, self.image, files, log).await,
            None => false,
        };
        if !taken && !self.tone.event(opcode, &start[..n], link, log).await {
            let _ = writeln!(log.stamp(), "cypress event {:#06x}, {} bytes, first {:02x?}: neither music nor a sound takes it", opcode, n, &start[..n.min(2)]);
        }
    }
}
