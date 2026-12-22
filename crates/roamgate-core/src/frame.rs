//! herdr-core's framed mode (schema/README.md, Framed mode): every frame is
//! `[channel u32 LE][kind u8][len u32 LE][payload]`, the payload at most
//! 16 MiB. Channel 0 carries JSON-RPC both ways; the others carry streams
//! (an attach, an event subscription), paced by credit.

/// The bytes before a payload.
pub const HEADER: usize = 9;
/// The largest payload the core sends or takes.
pub const MAX_PAYLOAD: usize = 16 * 1024 * 1024;

/// Channel 0: one JSON-RPC message; others: stream bytes.
pub const DATA: u8 = 0;
/// u32 LE: bytes the receiver consumed.
pub const CREDIT: u8 = 1;
/// The channel is over; from the core, a JSON reason.
pub const CLOSE: u8 = 2;
/// u16 LE cols, u16 LE rows.
pub const RESIZE: u8 = 3;
/// Viewer to core: 1 gained focus, 0 lost it.
pub const FOCUS: u8 = 4;
/// Viewer to core: JSON display facts.
pub const FACTS: u8 = 5;
/// Viewer to core: terminal-generated reply bytes, not human activity.
pub const AUTOMATIC_INPUT: u8 = 6;
/// Core to viewer: u16 LE cols, u16 LE rows, u8 flags (bit 0: this viewer leads).
pub const SIZE_CONTROL: u8 = 7;

/// One frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub channel: u32,
    pub kind: u8,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn new(channel: u32, kind: u8, payload: impl Into<Vec<u8>>) -> Self {
        Self {
            channel,
            kind,
            payload: payload.into(),
        }
    }

    /// A JSON-RPC message on channel 0.
    pub fn rpc(message: &serde_json::Value) -> Self {
        Self::new(0, DATA, message.to_string().into_bytes())
    }

    /// `bytes` consumed on `channel`.
    pub fn credit(channel: u32, bytes: u32) -> Self {
        Self::new(channel, CREDIT, bytes.to_le_bytes().to_vec())
    }

    pub fn resize(channel: u32, cols: u16, rows: u16) -> Self {
        let mut payload = cols.to_le_bytes().to_vec();
        payload.extend_from_slice(&rows.to_le_bytes());
        Self::new(channel, RESIZE, payload)
    }

    /// The frame's bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER + self.payload.len());
        bytes.extend_from_slice(&self.channel.to_le_bytes());
        bytes.push(self.kind);
        bytes.extend_from_slice(&(self.payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&self.payload);
        bytes
    }

    /// A CREDIT frame's bytes, or None for another kind or a short payload.
    pub fn credit_bytes(&self) -> Option<u32> {
        (self.kind == CREDIT).then_some(())?;
        Some(u32::from_le_bytes(self.payload.get(..4)?.try_into().ok()?))
    }

    /// A RESIZE frame's cols and rows.
    pub fn size(&self) -> Option<(u16, u16)> {
        (self.kind == RESIZE || self.kind == SIZE_CONTROL).then_some(())?;
        let cols = u16::from_le_bytes(self.payload.get(..2)?.try_into().ok()?);
        let rows = u16::from_le_bytes(self.payload.get(2..4)?.try_into().ok()?);
        Some((cols, rows))
    }

    /// A SIZE_CONTROL frame's cols, rows and whether this viewer leads.
    pub fn size_control(&self) -> Option<(u16, u16, bool)> {
        (self.kind == SIZE_CONTROL).then_some(())?;
        let (cols, rows) = self.size()?;
        Some((cols, rows, self.payload.get(4)? & 1 == 1))
    }
}

/// Why a byte stream is no frame stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    /// A header announced a payload over [`MAX_PAYLOAD`].
    TooLarge(usize),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge(len) => write!(f, "a frame of {len} bytes, over 16 MiB"),
        }
    }
}

/// Frames out of bytes that arrive in any split.
#[derive(Debug, Default)]
pub struct Decoder {
    buffer: Vec<u8>,
}

impl Decoder {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next whole frame, None until one is complete.
    pub fn next_frame(&mut self) -> Result<Option<Frame>, FrameError> {
        if self.buffer.len() < HEADER {
            return Ok(None);
        }
        let len = u32::from_le_bytes(self.buffer[5..9].try_into().expect("4 bytes")) as usize;
        if len > MAX_PAYLOAD {
            return Err(FrameError::TooLarge(len));
        }
        if self.buffer.len() < HEADER + len {
            return Ok(None);
        }
        let channel = u32::from_le_bytes(self.buffer[..4].try_into().expect("4 bytes"));
        let kind = self.buffer[4];
        let payload = self.buffer[HEADER..HEADER + len].to_vec();
        self.buffer.drain(..HEADER + len);
        Ok(Some(Frame {
            channel,
            kind,
            payload,
        }))
    }

    /// Bytes waiting for the rest of their frame.
    pub fn pending(&self) -> usize {
        self.buffer.len()
    }
}

/// What a stream's receiver owes the core: bytes consumed and not yet
/// credited back. Credit goes back once a quarter of the window is
/// consumed, so the core never waits on a viewer that keeps up.
#[derive(Debug, Clone)]
pub struct Credit {
    window: u32,
    owed: u32,
}

/// The credit a stream starts with.
pub const INITIAL_CREDIT: u32 = 256 * 1024;

impl Default for Credit {
    fn default() -> Self {
        Self::new(INITIAL_CREDIT)
    }
}

impl Credit {
    pub fn new(window: u32) -> Self {
        Self { window, owed: 0 }
    }

    /// `bytes` consumed: the CREDIT to send now, if any.
    pub fn consumed(&mut self, bytes: usize) -> Option<u32> {
        self.owed = self.owed.saturating_add(bytes as u32);
        (self.owed >= (self.window / 4).max(1)).then(|| std::mem::take(&mut self.owed))
    }

    /// Everything owed, for a stream that goes idle.
    pub fn flush(&mut self) -> Option<u32> {
        (self.owed > 0).then(|| std::mem::take(&mut self.owed))
    }
}

/// JSON lines out of a stream's bytes (an event subscription in framed
/// mode), whatever the frame boundaries.
#[derive(Debug, Default)]
pub struct Lines {
    pending: Vec<u8>,
}

impl Lines {
    /// The complete lines `bytes` finished, each parsed (a line that is no
    /// JSON is null).
    pub fn push(&mut self, bytes: &[u8]) -> Vec<serde_json::Value> {
        self.pending.extend_from_slice(bytes);
        let mut lines = Vec::new();
        while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let text = &line[..line.len() - 1];
            if text.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            lines.push(serde_json::from_slice(text).unwrap_or_default());
        }
        lines
    }
}
