//! The Cypress chip's serial port (SPP, its packets of group 0x04), over
//! which the PC talks to the watch: the packets' numbers, and sending
//! one packet.

use embassy_time::{Duration, Instant};

use super::streams::Streams;
use crate::drivers::cypress::{self, Link};
use crate::log::Log;

/// Event: a peer connected. Payload: address (6, reversed), handle (u16), 1 byte.
pub(super) const EVT_SPP_CONNECTED: u16 = 0x0401;
/// Event: the connection is gone. Payload: handle (u16).
pub(super) const EVT_SPP_DISCONNECTED: u16 = 0x0404;
/// Event: received data. Payload: handle (u16), data.
pub(super) const EVT_SPP_RX_DATA: u16 = 0x0406;
/// Event: the chip has sent our data on. Payload: handle (u16), status.
pub(super) const EVT_SPP_TX_COMPLETE: u16 = 0x0405;
/// Command: send data. Payload: handle (u16), data (stock: 0x080A7720).
pub(super) const CMD_SPP_DATA: u16 = 0x0403;
/// Largest data part of one serial-port packet (stock limit at 0x080A7748).
pub(super) const SPP_MAX_DATA: usize = 960;

/// Why a sending ended: its connection was closed. Whoever gets this
/// has to tell the server, which did not see the chip's packet.
pub(super) const PC_GONE: &str = "the PC disconnected";

/// Send one serial-port packet and wait until the chip has passed it on.
/// Returns true if the PC's frame confirmation ("062") arrived meanwhile:
/// the PC can answer before the chip reports the last packet as sent, and
/// that answer must not get lost. Packets for the music or a sound that
/// come meanwhile are answered (`streams`); they do not count among the
/// six other packets waited through, but the wait ends after 3 s.
pub(super) async fn spp_send(link: &mut Link, handle: [u8; 2], data: &[u8], streams: &mut Streams<'_>, log: &mut Log) -> Result<bool, &'static str> {
    let mut out = [0u8; 2 + SPP_MAX_DATA];
    out[..2].copy_from_slice(&handle);
    out[2..2 + data.len()].copy_from_slice(data);
    if !link.send(CMD_SPP_DATA, &out[..2 + data.len()]).await {
        return Err("the chip does not take data");
    }
    let mut confirmed = false;
    let mut others = 0;
    let begun = Instant::now();
    while others < 6 && begun.elapsed() < Duration::from_secs(3) {
        let (opcode, start) = match link.receive(Duration::from_millis(500)).await {
            Some(p) if p.opcode == EVT_SPP_TX_COMPLETE => return Ok(confirmed),
            Some(p) if is_close_of(&p, handle) => return Err(PC_GONE),
            Some(p) if is_frame_confirmation(&p) => {
                confirmed = true;
                others += 1;
                continue;
            }
            Some(p) => match streams.theirs(&p) {
                Some(theirs) => theirs,
                None => {
                    others += 1;
                    continue;
                }
            },
            None => {
                others += 1;
                continue;
            }
        };
        streams.take(opcode, start, link, log).await;
    }
    Err("no confirmation from the chip")
}

/// Whether the packet says that the connection `handle` is gone. The
/// chip says the same of other connections, with their numbers, while
/// this one goes on; the stock firmware compares them too (B.70:
/// 0x0806806C).
pub(super) fn is_close_of(p: &cypress::Packet<'_>, handle: [u8; 2]) -> bool {
    p.opcode == EVT_SPP_DISCONNECTED && p.payload.get(..2).is_none_or(|closed| closed == handle)
}

pub(super) fn is_frame_confirmation(p: &cypress::Packet<'_>) -> bool {
    p.opcode == EVT_SPP_RX_DATA && p.payload.len() > 2 && p.payload[2..].starts_with(b"062")
}
