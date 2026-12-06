//! Looking after the Bluetooth link: when it sleeps and the processor
//! may stop, what wakes it, whether the chip is still there, and bringing
//! the chip back when it is not. The chip is the only way to this
//! firmware from outside.
//!
//! Moved here from the main loop as it stood; the loop calls each part at
//! the place where its code was.

use core::fmt::Write;

use embassy_time::{Duration, Instant};

use crate::drivers::cypress::Link;
use crate::log::Log;
use crate::system::bluetooth;
use crate::system::bluetooth::pc::server::{Activity, Server};
use crate::system::keeping::Keeping;

/// Whether the Bluetooth link sleeps and the processor may stop while it
/// is dark and quiet.
const STOP_WHILE_DARK: bool = true;
/// How long it has to be quiet, with nobody connected, before the
/// Bluetooth link is closed and the processor may stop. It was 10 s
/// while the sleeping was being tried out. Worn for a day (2026-11-24)
/// the display went dark about 700 times, and those waits came to 1.4 h
/// of running at full power in the dark, about a third of the day's
/// drain. The stock app waits 6 or 24 ms (0x08096946 in B.70).
const STOP_AFTER: Duration = Duration::from_secs(2);
/// How long after a packet that asks nothing of the watch the link
/// sleeps again, if the chip woke it and nothing else came: the stock
/// app's longer time (0x08096946 in B.70). A connected phone sends such
/// a packet every 3.5 s on average (`cypress::EVT_HID_DATA`), and with
/// `STOP_AFTER` after each the watch was awake for about half of a
/// dark hour.
const NAP_AFTER: Duration = Duration::from_millis(24);
/// How long a pass waits for the chip meanwhile.
const NAP_WAIT: Duration = Duration::from_millis(30);
/// How often at most the log says how these short wakes went.
const NAP_REPORT: Duration = Duration::from_secs(60);
/// How long the main loop waits between passes while the processor may
/// stop; a button or the Apollo ends the wait at once.
const STOP_WAIT: Duration = Duration::from_secs(5);
/// How long the main loop waits for something from the Bluetooth chip
/// before its next pass: while anything is under way, and while the
/// display is dark and nothing is.
const BUSY_WAIT: Duration = Duration::from_millis(20);
const QUIET_WAIT: Duration = Duration::from_millis(200);

/// A Bluetooth chip that is down is switched off and on this long after
/// the last try, and after a few tries in vain less often.
const CHIP_RETRY: Duration = Duration::from_secs(30);
const CHIP_RETRY_SELDOM: Duration = Duration::from_secs(300);
const CHIP_TRIES_OFTEN: u32 = 5;
/// A Bluetooth chip that has said nothing for this long is asked for
/// its address, the question its set-up asks too; a link that sleeps
/// is woken for it. Without an answer in `ALIVE_ANSWER` it is asked
/// once more, and after `ALIVE_ASKS` questions in vain it is switched
/// off and on.
const ALIVE_EVERY: Duration = Duration::from_secs(300);
const ALIVE_ANSWER: Duration = Duration::from_secs(3);
const ALIVE_ASKS: u32 = 2;

pub(crate) struct LinkCare {
    /// The Bluetooth chip could not be set up again: since when (the
    /// last try), and how many tries there were.
    chip_down: Option<(Instant, u32)>,
    /// When the chip last said anything, the question whether it is
    /// still there that is not answered yet (when it was asked, and how
    /// often by now), and how many such questions were answered.
    chip_heard_at: Instant,
    alive_asked: Option<(Instant, u32)>,
    alive_answers: u32,
    /// Since when it has been quiet with nobody connected, and how many
    /// waits the processor could have stopped in.
    quiet_since: Option<Instant>,
    stop_waits: u32,
    /// How often the link was put to sleep, since when it sleeps, and
    /// when the chip last woke it.
    link_sleeps: u32,
    asleep_since: Instant,
    chip_called_at: Option<Instant>,
    /// The chip woke the link and nothing has come since but packets
    /// that ask nothing: when the last of them came, when the link woke,
    /// and the line about the waking, which is only written if more
    /// comes of it (seconds asleep, waits).
    nap: bool,
    nap_packet_at: Option<Instant>,
    woke_at: Instant,
    wake_unsaid: Option<(u64, u32)>,
    /// Those short wakes since the log last said so: how many, the time
    /// asleep before them and awake for them, in ms.
    naps: u32,
    naps_asleep: u64,
    naps_awake: u64,
    naps_since: Instant,
}

impl LinkCare {
    pub(crate) fn new() -> Self {
        let now = Instant::now();
        Self {
            chip_down: None,
            chip_heard_at: now,
            alive_asked: None,
            alive_answers: 0,
            quiet_since: None,
            stop_waits: 0,
            link_sleeps: 0,
            asleep_since: now,
            chip_called_at: None,
            nap: false,
            nap_packet_at: None,
            woke_at: now,
            wake_unsaid: None,
            naps: 0,
            naps_asleep: 0,
            naps_awake: 0,
            naps_since: now,
        }
    }

    /// How long this pass waits for something from the chip.
    pub(crate) fn wait(&self, quiet: bool) -> Duration {
        if self.nap {
            NAP_WAIT
        } else if quiet {
            QUIET_WAIT
        } else {
            BUSY_WAIT
        }
    }

    /// At the start of a pass.
    pub(crate) async fn retry(&mut self, link: &mut Link, log: &mut Log) {
        // A Bluetooth chip that could not be set up again is switched
        // off and on and tried once more, for as long as it takes: it
        // is the only way to this firmware from outside.
        if let Some((since, tries)) = self.chip_down {
            let gap = if tries <= CHIP_TRIES_OFTEN { CHIP_RETRY } else { CHIP_RETRY_SELDOM };
            if since.elapsed() >= gap {
                let back = link.power_cycle().await && bluetooth::set_up(link, log).await;
                let _ = writeln!(log.stamp(), "cypress: switched off and on again (try {}): the chip is {}", tries + 1, if back { "back" } else { "NOT back" });
                let _ = log.flush();
                self.chip_down = (!back).then(|| (Instant::now(), tries + 1));
                self.chip_heard_at = Instant::now();
            }
        }
    }

    /// With `quiet` worked out for this pass. True if the pass ended
    /// here, in a wait in which the processor could stop: the caller
    /// begins its next pass at once.
    pub(crate) async fn rest(&mut self, quiet: bool, to_headphones: bool, link: &mut Link, server: &Server, keep: &mut Keeping, log: &mut Log) -> bool {
        // The Bluetooth link sleeps and the processor may stop, the way
        // the stock app does it (its routines at 0x080969B6 and
        // 0x08096A58; see `cypress::Link::close`): after a while of dark
        // and quiet with nobody connected, and only while the chip's own
        // line says that it has nothing for us. The chip stays
        // connectable meanwhile, keeps what it has to say, and raises
        // that line, which wakes the link at once. So does the end of
        // the quiet: a button, the Apollo, a lit display. Not while
        // music or a sound goes to headphones: the chip then asks for
        // more every fraction of a second, and the link would be closed
        // and opened again and again between two of its requests.
        if quiet && !server.connected && !server.music.streaming() && !to_headphones {
            self.quiet_since.get_or_insert(Instant::now());
        } else {
            self.quiet_since = None;
            self.nap = false;
        }
        let napped = self.nap && self.nap_packet_at.is_some_and(|at| at.elapsed() >= NAP_AFTER);
        let sleep_now = STOP_WHILE_DARK
            && link.is_open()
            && !link.chip_wants_host()
            // Not with a question to the chip still open.
            && self.alive_asked.is_none()
            && self.quiet_since.is_some_and(|since| napped || since.elapsed() >= STOP_AFTER);
        // A waking of which more came than packets that ask nothing is
        // said in the log after all.
        if !self.nap || (sleep_now && !napped) {
            if let Some((asleep_ms, waits)) = self.wake_unsaid.take() {
                let _ = writeln!(log.stamp(), "stop: Bluetooth link was woken {} ms ago after {} s asleep ({} waits in which the processor could stop): the chip called", self.woke_at.elapsed().as_millis(), asleep_ms / 1000, waits);
            }
        }
        if sleep_now {
            link.close();
            let _ = crate::hal::wake::take_bluetooth_changed();
            if napped {
                // Back to sleep without a word and without saving the
                // log; the sleeping loop below saves it now and then.
                if let Some((asleep_ms, _)) = self.wake_unsaid.take() {
                    self.naps += 1;
                    self.naps_asleep += asleep_ms;
                    self.naps_awake += self.woke_at.elapsed().as_millis();
                }
            } else {
                if self.link_sleeps < 5 {
                    crate::hal::stop::allow();
                    let _ = write!(log.stamp(), "stop: Bluetooth link asleep after {} s of quiet; with nothing to run the HAL would enter ", STOP_AFTER.as_secs());
                    crate::hal::stop::write_outlook(log);
                    crate::hal::stop::forbid();
                    let _ = writeln!(log, "");
                }
                self.link_sleeps += 1;
                let _ = log.flush();
                keep.last_save = Instant::now();
            }
            self.nap = false;
            self.nap_packet_at = None;
            self.stop_waits = 0;
            self.asleep_since = Instant::now();
        }
        if !link.is_open() {
            let edge = crate::hal::wake::take_bluetooth_changed();
            let chip_calls = link.chip_wants_host() || edge;
            // The chip has said nothing for long: the link is woken to
            // ask whether it is still there (below).
            let ask = !chip_calls && self.quiet_since.is_some() && self.chip_down.is_none() && self.chip_heard_at.elapsed() >= ALIVE_EVERY;
            // The time has come to ask the phone for its connection
            // again (`system::bluetooth::reconnect`).
            let phone = server.reconnect.due();
            if self.quiet_since.is_none() || chip_calls || ask || phone {
                let opened = link.open();
                self.woke_at = Instant::now();
                if self.naps > 0 && (self.naps_since.elapsed() >= NAP_REPORT || !(opened && chip_calls)) {
                    let _ = writeln!(
                        log.stamp(),
                        "stop: in the last {} s the chip woke the link {} times for packets that ask nothing; asleep {} s before them, awake {} ms for them",
                        self.naps_since.elapsed().as_secs(),
                        self.naps,
                        self.naps_asleep / 1000,
                        self.naps_awake
                    );
                    (self.naps, self.naps_asleep, self.naps_awake) = (0, 0, 0);
                }
                if self.naps == 0 {
                    self.naps_since = Instant::now();
                }
                if opened && chip_calls {
                    // Said only if more comes of it than a packet that
                    // asks nothing.
                    self.nap = true;
                    self.nap_packet_at = None;
                    self.wake_unsaid = Some((self.asleep_since.elapsed().as_millis(), self.stop_waits));
                } else if opened && ask {
                    // Back to sleep as soon as the chip has answered,
                    // as after a packet that asks nothing.
                    self.nap = true;
                    self.nap_packet_at = None;
                } else {
                    if ask {
                        // Not asked over and over: again when the time
                        // is up once more.
                        self.chip_heard_at = Instant::now();
                    }
                    let _ = writeln!(
                        log.stamp(),
                        "stop: Bluetooth link {} after {} s asleep ({} waits in which the processor could stop): {}",
                        if opened { "awake" } else { "could NOT be woken" },
                        self.asleep_since.elapsed().as_secs(),
                        self.stop_waits,
                        if chip_calls { "the chip called" } else if ask { "to ask the chip whether it is there" } else if phone { "to ask the phone for its connection" } else { "the quiet ended" }
                    );
                }
                self.quiet_since = None;
                self.chip_called_at = chip_calls.then(Instant::now);
            } else {
                // Ten minutes up: this start has settled
                // (`logic::stay`). Here too, or a watch lying dark
                // would not settle before something wakes it.
                if !keep.settled && Instant::now().as_secs() >= crate::logic::stay::SETTLED_AFTER_S {
                    keep.settled = true;
                    crate::system::bluetooth::pc::server::settle(log);
                }
                keep.save_clock_when_due(log);
                // The log is written out now and then, awake.
                if log.pending() && keep.last_save.elapsed() > Duration::from_secs(120) {
                    let _ = log.flush();
                    keep.last_save = Instant::now();
                }
                self.stop_waits += 1;
                crate::hal::stop::allow();
                let _ = embassy_time::with_timeout(STOP_WAIT, crate::hal::wake::edge()).await;
                crate::hal::stop::forbid();
                return true;
            }
        }
        false
    }

    /// Before the pass waits for the chip.
    pub(crate) async fn ask_alive(&mut self, link: &mut Link, server: &mut Server, log: &mut Log) {
        // Is the Bluetooth chip still there? It is the only way to this
        // firmware from outside, and one that hangs says nothing. After
        // a long silence it is asked for its address; whatever it sends
        // counts as an answer.
        if self.chip_down.is_some() {
            // It is being switched off and on already.
            self.alive_asked = None;
        }
        if self.chip_down.is_none() && link.is_open() && !server.transferring() {
            let ask = match self.alive_asked {
                None => (self.chip_heard_at.elapsed() >= ALIVE_EVERY).then_some(1),
                Some((at, _)) if at.elapsed() < ALIVE_ANSWER => None,
                Some((_, asks)) if asks < ALIVE_ASKS => Some(asks + 1),
                Some((_, asks)) => {
                    let _ = writeln!(log.stamp(), "cypress: {} questions whether it is there, after {} s of silence, were not answered; switching it off and on", asks, self.chip_heard_at.elapsed().as_secs());
                    server.chip_gone(log);
                    let back = link.power_cycle().await && bluetooth::set_up(link, log).await;
                    let _ = writeln!(log.stamp(), "cypress: the chip is {}", if back { "back" } else { "NOT back; tried again later" });
                    let _ = log.flush();
                    self.chip_down = (!back).then(|| (Instant::now(), 1));
                    self.chip_heard_at = Instant::now();
                    self.alive_asked = None;
                    None
                }
            };
            if let Some(asks) = ask {
                if !link.send(crate::drivers::cypress::CMD_READ_LOCAL_BDA, &[]).await {
                    let _ = writeln!(log.stamp(), "cypress: the question whether it is there could not be sent (the chip did not let us send within 1 s)");
                }
                self.alive_asked = Some((Instant::now(), asks));
            }
        }
    }

    /// After the pass has waited for the chip, with what came.
    pub(crate) async fn heard(&mut self, activity: Activity, link: &mut Link, server: &mut Server, log: &mut Log) {
        if activity != Activity::Idle {
            // Whatever it was, the chip is there.
            if let Some((at, asks)) = self.alive_asked.take() {
                self.alive_answers += 1;
                if self.alive_answers <= 5 || asks > 1 {
                    let _ = writeln!(log.stamp(), "cypress: asked whether it is there after {} s of silence (question {}): a packet came {} ms later (time {})", self.chip_heard_at.elapsed().as_secs(), asks, at.elapsed().as_millis(), self.alive_answers);
                }
            }
            self.chip_heard_at = Instant::now();
        }
        match activity {
            Activity::Nothing if self.nap => self.nap_packet_at = Some(Instant::now()),
            Activity::Handled => self.nap = false,
            _ => {}
        }
        // The chip started again by itself: set up as at this firmware's
        // start, which is what the stock app does on that packet.
        if server.take_chip_started() {
            let back = bluetooth::configure(link, log).await;
            let _ = writeln!(log.stamp(), "cypress: set up again after its own start: {}", if back { "done" } else { "FAILED; switched off and on later" });
            self.chip_down = (!back).then(|| (Instant::now(), 0));
        }
    }

    /// At the end of a pass.
    pub(crate) async fn silent_caller(&mut self, activity: Activity, link: &mut Link, server: &mut Server, log: &mut Log) {
        // The chip woke the link and then said nothing: that is how the
        // chip looked when it was lost once (2026-11-23, with the "ready"
        // line not yet driven by hand). Switched off and on, it works
        // again.
        if activity != Activity::Idle {
            self.chip_called_at = None;
        } else if self.chip_called_at.is_some_and(|at| at.elapsed() > Duration::from_secs(5)) {
            self.chip_called_at = None;
            if link.chip_wants_host() {
                let _ = writeln!(log.stamp(), "stop: the chip has been calling for 5 s and said nothing; switching it off and on");
                server.chip_gone(log);
                let back = link.power_cycle().await && bluetooth::set_up(link, log).await;
                let _ = writeln!(log.stamp(), "stop: the chip is {}", if back { "back" } else { "NOT back; tried again later" });
                self.chip_down = (!back).then(|| (Instant::now(), 1));
            } else {
                let _ = writeln!(log.stamp(), "stop: the chip called, said nothing and stopped calling");
            }
        }
    }
}
