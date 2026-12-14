//! Host PCM adapter. The same bounded native Codec2 backend and packet framing
//! as handheld firmware; original Opus controls/events remain compatible.
use crate::Error;
use lxst_codec2::{Codec, Mode};
use lxst_core::{
    AudioCodec, Codec2Backend, Codec2Mode, Codec2PacketCodec, CodecKind, Frame, OpusEncoderState,
    OpusPacketDecoder, Profile, RawAudioFrame,
};

struct Native(Box<Codec>);
impl Codec2Backend for Native {
    type Error = &'static str;
    fn mode(&self) -> Codec2Mode {
        wire_mode(self.0.mode())
    }
    fn encode_native(&mut self, pcm: &[i16], bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.0
            .encode(pcm, bytes)
            .map_err(|_| "invalid native frame")
    }
    fn decode_native(&mut self, bytes: &[u8], pcm: &mut [i16]) -> Result<(), Self::Error> {
        self.0
            .decode(bytes, pcm)
            .map_err(|_| "invalid native frame")
    }
}
fn wire_mode(mode: Mode) -> Codec2Mode {
    match mode {
        Mode::Rate1600 => Codec2Mode::Mode1600,
        Mode::Rate3200 => Codec2Mode::Mode3200,
        Mode::Rate700C => Codec2Mode::Mode700C,
        Mode::Rate1200 => Codec2Mode::Mode1200,
        Mode::Rate1300 => Codec2Mode::Mode1300,
        Mode::Rate1400 => Codec2Mode::Mode1400,
        Mode::Rate2400 => Codec2Mode::Mode2400,
    }
}

fn native_mode(mode: Codec2Mode) -> Mode {
    match mode {
        Codec2Mode::Mode700C => Mode::Rate700C,
        Codec2Mode::Mode1200 => Mode::Rate1200,
        Codec2Mode::Mode1300 => Mode::Rate1300,
        Codec2Mode::Mode1400 => Mode::Rate1400,
        Codec2Mode::Mode1600 => Mode::Rate1600,
        Codec2Mode::Mode2400 => Mode::Rate2400,
        Codec2Mode::Mode3200 => Mode::Rate3200,
    }
}

fn new_codec(mode: Mode) -> Box<Codec> {
    let mut storage = Box::<Codec>::new_uninit();
    Codec::initialise(&mut storage, mode);
    // SAFETY: initialise completed in final storage above.
    unsafe { storage.assume_init() }
}

/// Ratspeak fork: the Codec2 mode and speech per packet a Codec2 call sends in
/// place of its profile's own (`TelephonyControl::SetCodec2Transmit`).
///
/// The packet keeps LXST's Codec2 framing: the mode header, then whole native
/// frames. Receivers follow the header and decode every whole native frame, as
/// Python `LinkSource` does; rsLXST before this decodes only 700C, 1600 and
/// 3200, at any packet length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Codec2Transmit {
    pub mode: Codec2Mode,
    /// Speech per packet: a whole number of the mode's native frames (20 ms
    /// for 2400 and 3200, 40 ms for the others), at most
    /// [`Codec2Transmit::MAX_FRAME_MS`] and [`Codec2Transmit::MAX_PAYLOAD_BYTES`].
    pub frame_ms: u16,
}

impl Codec2Transmit {
    /// The most speech in one packet.
    pub const MAX_FRAME_MS: u16 = 1_200;
    /// The largest payload: with LXST's framing (a few bytes) it stays inside
    /// the 431-byte MDU of a Link over Reticulum's 500-byte MTU.
    pub const MAX_PAYLOAD_BYTES: usize = 400;

    /// `None` unless the packet holds a whole number of native frames, one to
    /// [`Self::MAX_FRAME_MS`], in at most [`Self::MAX_PAYLOAD_BYTES`].
    pub fn new(mode: Codec2Mode, frame_ms: u16) -> Option<Self> {
        let native_ms = native_mode(mode).samples() / 8;
        let transmit = Self { mode, frame_ms };
        (frame_ms > 0
            && frame_ms <= Self::MAX_FRAME_MS
            && usize::from(frame_ms).is_multiple_of(native_ms)
            && transmit.payload_bytes() <= Self::MAX_PAYLOAD_BYTES)
            .then_some(transmit)
    }

    /// PCM samples per packet, mono 8 kHz.
    pub const fn sample_frames(self) -> usize {
        self.frame_ms as usize * 8
    }

    /// Payload bytes including the mode header, excluding the outer codec byte.
    pub fn payload_bytes(self) -> usize {
        let mode = native_mode(self.mode);
        1 + self.sample_frames() / mode.samples() * mode.bytes()
    }
}

enum Codec2Framing {
    Profile(Codec2PacketCodec<Native>),
    Transmit {
        codec: Box<Codec>,
        transmit: Codec2Transmit,
    },
}

pub(crate) struct Codec2Audio {
    framing: Codec2Framing,
    pcm: Vec<i16>,
}
impl Codec2Audio {
    fn with_transmit(transmit: Codec2Transmit) -> Result<Self, Error> {
        let transmit = Codec2Transmit::new(transmit.mode, transmit.frame_ms)
            .ok_or_else(|| Error::Audio("invalid Codec2 transmit packet length".into()))?;
        Ok(Self {
            pcm: vec![0; transmit.sample_frames()],
            framing: Codec2Framing::Transmit {
                codec: new_codec(native_mode(transmit.mode)),
                transmit,
            },
        })
    }

    fn new(profile: Profile) -> Result<Self, Error> {
        let mode = match profile {
            Profile::BandwidthUltraLow => Mode::Rate700C,
            Profile::BandwidthVeryLow => Mode::Rate1600,
            Profile::BandwidthLow => Mode::Rate3200,
            _ => return Err(Error::Audio("unsupported native Codec2 profile".into())),
        };
        let backend = Native(new_codec(mode));
        let codec =
            Codec2PacketCodec::new(profile, backend).map_err(|e| Error::Audio(e.to_string()))?;
        Ok(Self {
            pcm: vec![0; codec.sample_frames()],
            framing: Codec2Framing::Profile(codec),
        })
    }
    fn encode(&mut self, frame: &RawAudioFrame) -> Result<Frame, Error> {
        if frame.channels != 1
            || frame.samples.len() != self.pcm.len()
            || frame.samples.iter().any(|v| !v.is_finite())
        {
            return Err(Error::Audio(
                "invalid Codec2 PCM shape or non-finite sample".into(),
            ));
        }
        for (to, from) in self.pcm.iter_mut().zip(&frame.samples) {
            *to = (from.clamp(-1.0, 1.0) * 32768.0)
                .round()
                .clamp(-32768.0, 32767.0) as i16;
        }
        let result = match &mut self.framing {
            Codec2Framing::Profile(codec) => {
                let mut payload = vec![0; codec.payload_bytes()];
                codec
                    .encode_into(&self.pcm, &mut payload)
                    .map(|_| payload)
                    .map_err(|e| Error::Audio(e.to_string()))
            }
            Codec2Framing::Transmit { codec, transmit } => {
                encode_transmit(codec, *transmit, &self.pcm)
            }
        };
        self.pcm.fill(0);
        Ok(Frame::new(CodecKind::Codec2, result?))
    }
}

fn encode_transmit(
    codec: &mut Codec,
    transmit: Codec2Transmit,
    pcm: &[i16],
) -> Result<Vec<u8>, Error> {
    let mode = native_mode(transmit.mode);
    let mut payload = Vec::with_capacity(transmit.payload_bytes());
    payload.push(transmit.mode.header());
    let mut native = [0u8; 8];
    for chunk in pcm.chunks_exact(mode.samples()) {
        let bytes = &mut native[..mode.bytes()];
        codec
            .encode(chunk, bytes)
            .map_err(|_| Error::Audio("invalid native frame".into()))?;
        payload.extend_from_slice(bytes);
    }
    Ok(payload)
}
pub(crate) enum AudioEncoder {
    Opus(Box<OpusEncoderState>),
    Codec2(Codec2Audio),
}
impl AudioEncoder {
    #[cfg(test)]
    pub(crate) fn new(profile: Profile) -> Result<Self, Error> {
        Self::with_codec2_transmit(profile, None)
    }
    /// A Codec2 profile sends `transmit` when given; Opus ignores it.
    pub(crate) fn with_codec2_transmit(
        profile: Profile,
        transmit: Option<Codec2Transmit>,
    ) -> Result<Self, Error> {
        match (profile.audio_codec(), transmit) {
            (AudioCodec::Opus(_), _) => Ok(Self::Opus(Box::new(OpusEncoderState::new(profile)?))),
            (AudioCodec::Codec2(_), Some(transmit)) => {
                Ok(Self::Codec2(Codec2Audio::with_transmit(transmit)?))
            }
            (AudioCodec::Codec2(_), None) => Ok(Self::Codec2(Codec2Audio::new(profile)?)),
        }
    }
    pub(crate) fn encode_frame(&mut self, frame: &RawAudioFrame) -> Result<Frame, Error> {
        match self {
            Self::Opus(codec) => Ok(codec.encode_frame(frame)?),
            Self::Codec2(codec) => codec.encode(frame),
        }
    }
}
const CODEC2_SAMPLE_RATE_HZ: u32 = 8_000;

/// Follows the codec and Codec2 mode of each received frame, as Python `LinkSource`
/// does, and converts the output to the local profile's sample rate and channels.
pub(crate) struct ReceiveDecoder {
    sample_rate_hz: u32,
    channels: u8,
    opus: Option<OpusPacketDecoder>,
    codec2: Vec<(Codec2Mode, Box<Codec>)>,
}

impl ReceiveDecoder {
    pub(crate) fn new(profile: Profile) -> Self {
        Self {
            sample_rate_hz: profile.sample_rate_hz(),
            channels: profile.channels(),
            opus: None,
            codec2: Vec::new(),
        }
    }

    pub(crate) fn decode_frame(&mut self, frame: &Frame) -> Result<RawAudioFrame, Error> {
        match frame.codec {
            CodecKind::Opus => {
                if self.opus.is_none() {
                    self.opus = Some(OpusPacketDecoder::new(self.sample_rate_hz, self.channels)?);
                }
                let decoder = self
                    .opus
                    .as_mut()
                    .expect("Opus decoder exists after creation");
                Ok(decoder.decode_packet(&frame.payload)?)
            }
            CodecKind::Codec2 => self.decode_codec2(&frame.payload),
            other => Err(Error::Audio(format!("unexpected media codec {other:?}"))),
        }
    }

    fn decode_codec2(&mut self, payload: &[u8]) -> Result<RawAudioFrame, Error> {
        let (&header, bytes) = payload
            .split_first()
            .ok_or_else(|| Error::Audio("empty Codec2 frame".into()))?;
        let wire_mode =
            Codec2Mode::from_header(header).map_err(|error| Error::Audio(error.to_string()))?;
        let mode = native_mode(wire_mode);
        let index = match self.codec2.iter().position(|(m, _)| *m == wire_mode) {
            Some(index) => index,
            None => {
                self.codec2.push((wire_mode, new_codec(mode)));
                self.codec2.len() - 1
            }
        };
        let codec = &mut self.codec2[index].1;
        // Python decodes every whole native frame in the payload.
        let mut pcm = vec![0i16; mode.samples()];
        let mut samples = Vec::with_capacity(bytes.len() / mode.bytes() * mode.samples());
        for chunk in bytes.chunks_exact(mode.bytes()) {
            codec
                .decode(chunk, &mut pcm)
                .map_err(|_| Error::Audio("invalid native frame".into()))?;
            samples.extend(pcm.iter().map(|v| f32::from(*v) / 32768.0));
        }
        let mono = RawAudioFrame::new(1, samples).map_err(|e| Error::Audio(e.to_string()))?;
        mono.resampled(CODEC2_SAMPLE_RATE_HZ, self.sample_rate_hz)
            .with_channels(self.channels)
            .map_err(|e| Error::Audio(e.to_string()))
    }
}
