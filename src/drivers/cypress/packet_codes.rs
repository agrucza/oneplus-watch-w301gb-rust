//! The numbers of the packets the watch and the Bluetooth chip send
//! each other, and what each one carries (the packet itself: see the
//! opening comment of `cypress`).

// Commands (opcode = group << 8 | code), as sent by the stock app.
/// Set the chip's Bluetooth address: 6 bytes, last byte of the address first
/// (stock: 0x0806873E).
pub const CMD_SET_LOCAL_BDA: u16 = 0x0003;
/// Hand stored pairing data back to the chip: id (u16 LE) + data
/// (stock: 0x0806881A).
pub const CMD_PUSH_NVRAM_DATA: u16 = 0x0005;
/// Set discoverable / connectable: 2 bytes, 0 or 1 each (stock: 0x0806876E).
pub const CMD_SET_VISIBILITY: u16 = 0x0008;
/// Ask for the chip's Bluetooth address.
pub const CMD_READ_LOCAL_BDA: u16 = 0x000F;
/// Make the chip forget a record: its id (u16 LE). Only ever sent for a
/// device the wearer removes, together with clearing its slot in the
/// pairing file (stock: 0x08068922).
pub const CMD_DELETE_NVRAM_DATA: u16 = 0x0006;
/// Allow pairing: 1 byte, 1 = allowed. The stock app sends it once after
/// the chip has started and never takes it back (0x0802AF58).
pub const CMD_SET_PAIRING_MODE: u16 = 0x0009;
/// Answer the chip's question whether a pairing's number is right: the
/// peer's address, last byte first, then 1 for yes or 0 for no (stock:
/// 0x080689F0).
pub const CMD_USER_CONFIRMATION: u16 = 0x000B;
/// The name the watch is found under: its bytes, no end mark (stock:
/// 0x0806886C).
pub const CMD_SET_LOCAL_NAME: u16 = 0x0012;

// Events seen so far.
/// Answer to most commands: 1 byte, 0 = accepted.
/// Search for devices that can be found: `[1]` starts it, `[0]` ends
/// it (the stock app's 0x0802B050 and 0x0802B062).
pub const CMD_INQUIRY: u16 = 0x0007;
/// A device the search found (`logic::bluetooth::inquiry`), and the search's end.
pub const EVT_INQUIRY_RESULT: u16 = 0x0006;
pub const EVT_INQUIRY_COMPLETE: u16 = 0x0007;
/// Connect to an audio device: its address as the search reported it,
/// then 1 (the stock app's 0x08063A76 and 0x080BC7BC).
pub const CMD_AUDIO_CONNECT: u16 = 0x0501;
/// End the audio connection with this handle (the stock app's
/// 0x08063AF4 and 0x080BC7F4).
pub const CMD_AUDIO_DISCONNECT: u16 = 0x0502;
/// An audio device is connected: its address and a handle (u16).
pub const EVT_AUDIO_CONNECTED: u16 = 0x0502;
/// The stock app shows "connect failed" at this one.
pub const EVT_AUDIO_CONNECT_FAILED: u16 = 0x0504;
pub const EVT_AUDIO_DISCONNECTED: u16 = 0x0505;
/// The connected audio device's name: its address, a length, the name
/// (measured; the stock app writes it to the pairing table).
pub const EVT_AUDIO_NAME: u16 = 0x0514;
/// A sound to connected headphones (`system::bluetooth::tone`): where it goes
/// (1 the headphones), the volume (0 to 15), the start of a stream of
/// samples (the rate in two bytes), a piece of it, and its end.
pub const CMD_AUDIO_OUTPUT: u16 = 0x050C;
pub const CMD_AUDIO_VOLUME: u16 = 0x051B;
pub const CMD_AUDIO_TONE_START: u16 = 0x050D;
pub const CMD_AUDIO_DATA: u16 = 0x0508;
pub const CMD_AUDIO_NO_MORE: u16 = 0x0509;
/// The chip asks for the next piece, and says a source has played out.
/// The chip's answer to a command of the audio group: 0 is "taken".
pub const EVT_AUDIO_STATUS: u16 = 0x0501;
pub const EVT_AUDIO_DATA_REQUEST: u16 = 0x050A;
pub const EVT_AUDIO_PLAYED_OUT: u16 = 0x0512;
/// Music to connected headphones (`system::bluetooth::music`): start (codec,
/// the handle, 2, 1), stop or pause (the handle), "drop what you hold",
/// and what the player is doing (1 playing or 0, then eight zeros).
pub const CMD_AUDIO_START: u16 = 0x0503;
pub const CMD_AUDIO_STOP: u16 = 0x0504;
pub const CMD_AUDIO_DROP: u16 = 0x051A;
pub const CMD_PLAYER_STATUS: u16 = 0x0706;
/// The chip has started, is through with what it was given, cannot
/// play the file, and an event the stock app answers with the drop.
pub const EVT_AUDIO_STARTED: u16 = 0x0507;
pub const EVT_AUDIO_ENDED: u16 = 0x050B;
pub const EVT_AUDIO_FILE_ERROR: u16 = 0x050C;
pub const EVT_AUDIO_DROP_ASKED: u16 = 0x050D;
/// The headphones' buttons.
pub const EVT_BUTTON_PLAY: u16 = 0x0703;
pub const EVT_BUTTON_PAUSE: u16 = 0x0705;
pub const EVT_BUTTON_NEXT: u16 = 0x0706;
pub const EVT_BUTTON_PREVIOUS: u16 = 0x0707;
/// The headphones' own volume, in the chip maker's published protocol
/// (the stock app uses neither): the headphones say what it is, and
/// the host sets it. Both carry the remote-control connection's handle
/// (u16) and the volume in hundredths.
pub const EVT_HEADPHONE_VOLUME: u16 = 0x070C;
pub const CMD_HEADPHONE_VOLUME: u16 = 0x1113;
pub const EVT_COMMAND_STATUS: u16 = 0x0001;
/// Data on the connection the phone keeps to the watch as an input
/// device (the stock app's camera remote, "BT_CAMERA", uses it to send
/// key presses). Measured with a phone connected: 3 bytes, `02 01 00`,
/// every 3.5 s on average. The stock app's handler for this group
/// (0x08067C44 in B.70) takes only 0x0601 and 0x0604 and so ignores it.
pub const EVT_HID_DATA: u16 = 0x0603;
/// The chip has (re)started and is ready for commands.
pub const EVT_DEVICE_STARTED: u16 = 0x0005;
/// Answer to `CMD_READ_LOCAL_BDA`: 6 bytes, first byte of the address first.
pub const EVT_LOCAL_BDA: u16 = 0x000D;
/// A record the host is to keep and hand back after every start of the
/// chip: id (u16 LE), then the peer's address and its keys. Never to be
/// written to the log.
pub const EVT_NVRAM_DATA: u16 = 0x0004;
/// A pairing has ended; the stock app shows a failure if the first byte
/// is 5 and does nothing otherwise (0x0802BBFC).
pub const EVT_PAIRING_COMPLETE: u16 = 0x0008;
/// The chip asks whether a pairing's number is right: the peer's address,
/// first byte first (measured: the same order as in the record that
/// follows), then the number (u32 LE).
pub const EVT_USER_CONFIRMATION: u16 = 0x000B;
