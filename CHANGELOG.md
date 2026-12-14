# Changelog

## Unreleased

### Ratspeak fork

- A caller starts its audio when the callee's CONNECTING arrives, together with its own ESTABLISHED, instead of waiting for the callee's ESTABLISHED. Over a slow radio that packet came a few hundred milliseconds later, so audio streams a host started on the ESTABLISHED snapshot were refused and the caller stayed mute and deaf; a lost one did the same for the whole call. The wire is unchanged.
- Hanging up sends the LINKCLOSE three times, at once and after 1 and 2.5 seconds, before the Link endpoint is released, for the caller and the callee alike. Reticulum does not acknowledge a LINKCLOSE; over a half-duplex radio one copy was often lost, and the peer kept the call until its Link went stale, minutes later. Each copy is encrypted afresh, so a relay that forwarded one does not drop the next as a duplicate. Packets that arrive on a closing Link are dropped; the peer's own LINKCLOSE, or the transport ending the endpoint, stops the repeats, and the caller's Link binding and temporary destination are released then too.
- `TelephonyService::call_link_closes()` says who closed the Link of a call that ended from the other side: on its `CallTerminated { reason: None }`, `take(link_id)` is `Some(CallLinkClose::PeerClosed)` for the peer's authenticated LINKCLOSE, `Some(CallLinkClose::LinkLost)` when Reticulum closed the Link (stale, interface gone, failed send), and `None` for a local hang-up or any other end. Additive API.

- `lxst-codec2` encodes and decodes Codec2 1200, 1300, 1400 and 2400 (`Mode::Rate1200` and the others, `Mode::ALL`), the pinned port's own code, checked against the C codec2's `c2enc`/`c2dec`. A call's receiver now plays every Codec2 mode header (0x00-0x06) instead of reporting 1200, 1300, 1400 and 2400 as unsupported, at any packet length, as Python `LinkSource` does. `lxst_codec2::Mode` gains four variants: additive for constructors, not for exhaustive matches (the enum is not `#[non_exhaustive]`).
- `TelephonyControl::SetCodec2Transmit { profile, transmit }` makes a Codec2 call send another Codec2 mode, or more speech per packet (`Codec2Transmit { mode, frame_ms }`, up to 1.2 s and 400 bytes), while its profile stays the one negotiated; `None` sends the profile's own again. The packet keeps LXST's Codec2 framing. A 700C transmit at 400 ms is the profile's own packet byte for byte; longer 700C packets play on every rsLXST and Python receiver, other modes on Python and on rsLXST from this release. Additive for constructors, not for exhaustive matches: `TelephonyControl` gains a variant.
- `TelephonyService::call_link_paths()` gives the path each call Link learned when it was established, for the caller and the callee alike, before the callee signals AVAILABLE and so before the caller identifies: `get(link_id)` is a `CallLinkPath { mtu, rtt, hops }` (the agreed Link MTU, the handshake's round trip, the hops) until the Link closes; `TelephonyRnsEndpoint::link_path(link_id)` reads it from an open Link. A Link MTU of 564 or less means some hop could be a slow radio (an RNode leaves 508 or 500); Ratspeak uses it with the round trip to keep a normal call off a LoRa radio. `TelephonyControl::SendSignal { signal }` sends one signal on the active call's Link without changing the call, as Python `Telephone.signal`; a `Signal::Raw` value the peer does not know is ignored by every rsLXST and Python LXST peer. Additive for constructors, not for exhaustive matches: `TelephonyControl` gains a variant.
- The end of a push-to-talk press is no longer lost. Releasing a live press (`AudioTransmitGate::released()`) still sends the audio queued before the release, and a Codec2 stream accepts a last PCM frame shorter than a packet, of whole native frames (`Codec2Transmit::native_sample_frames()`, down to one): it goes out as a shorter packet of the same framing, which every rsLXST and Python receiver decodes frame by frame. Before, the queued audio and the host's unfinished packet were dropped, up to a packet of speech. A full packet is unchanged byte for byte; a new press still drops stale audio, and nothing captured after a release, nor after an expired press, is sent. `Codec2Transmit::for_profile(profile)` gives a Codec2 profile's own packet. Additive API (new methods only).

## 0.4.0 - 2026-11-13

### Added

- **Call modes**: calls can be full or half duplex, as in LXST 0.6.0, and switch during a call. `TelephonyControl::Call` takes a `mode`; `None` is full duplex.
- **Stamped calls**: call announces and link requests carry stamps when Reticulum's `[stamps]` settings ask for them, and call links use Link MTU discovery.

### Fixed and improved

- Calls connect as in LXST 0.6.0: the callee is established as soon as it answers, and a lost setup packet no longer ends a call. Check `audio_started` to know when audio is running.
- An outgoing call ends if the callee doesn't ring within `connect_timeout` (5 seconds by default), and the line is busy while a call looks for its path.
- `lxst-embedded` sessions use LXST 0.6.0's ring, wait, and connect times; change them with `SessionConfig::times`.
- The first announce goes out 5 seconds after start, with no startup burst by default.
- `opus-rs` 0.1.42 fixes a decoder crash on a crafted packet, and a damaged frame is now skipped instead of dropping its whole packet.

### Build and compatibility

- rsLXST now uses rsReticulum `~1.5.0`, whose default storage builds a bundled SQLite and needs a C compiler.
- API changes, including the removed answer retry, call modes, and async outgoing link calls, are listed in the [migration guide](api/migrations/next.md).

## 0.3.1 - 2026-11-08

- Telephony wakes on Link events instead of polling, polls once a second when
  idle, and sends announces on their own deadline instead of the idle tick.
- Replaced the AGPL license text with the LXST license.
- Uses the rsReticulum `~1.4.0` dependency line; the `v0.3.0` release used
  `~1.3.0`.
- Retire outgoing calls when Link-request dispatch or handshake queue admission
  fails, and keep established traffic bound to the original interface owner.

## 0.3.0 - 2026-10-12

### Added

- Added native Codec2 telephony streams and revocable push-to-talk input leases, with explicit audio reconfiguration and completion events.

### Embedded sessions

- Reduce 700C encoding work on constrained devices while preserving bit-exact output.

- Implement bounded native Codec2 700C and advertise standard ULBW alongside
  VLBW/LBW, with C-oracle fixtures and bidirectional Python/Rust interoperability.
  Device CPU, stack, acoustic quality and RF usability still require qualification.

- Add a no_std LXST boundary with fixed parser/queue limits and authenticated,
  accepted, audio-ready PTT gating. Share profile IDs, codec aggregation and
  call transitions with the host API. Bound profile fallback and answer retries;
  fence audio reconfiguration completions and require release after a Talk timeout.

### Codec foundations

- Add an opt-in, allocation-free `no_std` native Rust Codec2 crate for 1600/3200
  bit/s. Initialize in caller-owned storage; isolate decoder randomness; use the
  same Rust math on host and MCU; reject wrong native frame sizes. Correct the
  inherited real-FFT input-copy truncation. Preserve upstream source/license
  provenance. Target audio, CPU/stack and live integration remain separate gates.

- Add a fixed-profile Codec2 packet adapter over caller-owned PCM16/output
  buffers and an application-supplied native backend. Reject malformed lengths,
  unexpected modes and insufficient capacity before codec processing; stop
  further processing after a backend failure. Preserve native 700C frame padding.
  Native Codec2 telephony streams use this adapter boundary.

### Build and compatibility

- Raised the host source-build minimum to Rust 1.89 and qualified the corresponding protocol dependency update.
- Kept the standalone `lxst-codec2` and `lxst-embedded` minimum at Rust 1.87, with an independent MCU library check.
- Added variants to the experimental telephony event, control, and error enums; downstream exhaustive matches must handle the new cases.

- Migrated rsReticulum compatibility to the explicit `~1.3.0` line for nullable
  interface discovery and bounded RNode announce admission. Codec dependencies,
  telephony APIs and the standalone embedded compiler minimum are unchanged.


## 0.2.0 - 2026-08-17

- Document the existing registered `TelephonyService` seam as the canonical
  experimental embedding boundary, with compiled canonical/retained consumer
  contracts and no public API or runtime behavior change.

- Classified all three pre-1.0 packages as experimental and added pinned,
  CI-enforced public API snapshots without changing visibility or signatures.
- Replace the locally modified Opus 0.1.19 snapshot with exact upstream
  `opus-rs` 0.1.29 using heap-backed codec state, raise the unified stack MSRV
  to Rust 1.87, retain Android ARMv7 support, and explicitly exclude Android
  i686 from the supported artifact matrix.
- Record the exact vendored `opus-rs` lineage and local patch ledger, and add a
  locked, CI-checked production dependency license inventory.

- Replaced finite telephony announce handlers with validated destination
  recall and one deadline-bound path request, while preserving cached-path
  refresh, stale-path removal, final path confirmation, and hop refresh.
- Pinned every established telephony Link to the immutable interface that
  completed its handshake; wrong-interface traffic is rejected before crypto,
  accounting, or audio processing, and interface loss closes the call.
- Moved signalling, identification, keepalives, and close packets to ordered
  typed Link endpoint delivery. Final teardown now drains before atomic endpoint
  and temporary-destination removal.
- Kept realtime media bounded and receipt-free with exact-interface
  best-effort delivery and explicit backpressure drop accounting.
- Made live Python Telephone/TCP interoperability tests opt-in so the ordinary
  locked workspace test gate remains local and non-live.
- Advanced the experimental source boundary to 0.2 for the current telephony,
  exact-Link, Opus, and rsReticulum 1.2 integration APIs.

## 0.1.2 - 2026-07-26

- Updated the Reticulum dependency baseline to rsReticulum 1.1.0.
- Aligned telephony compatibility fixtures with current interface and
  responder Link registration behaviour.
