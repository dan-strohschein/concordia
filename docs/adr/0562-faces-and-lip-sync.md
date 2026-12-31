# ADR-0562: Faces and lip sync
- Status: Proposed (M24 24.2 planning, 2026-12-30)
- Date: 2026-12-30
- Builds on: ADR-0002 (subscription-first), ADR-0262 (`PresentedPose`), ADR-0453 (`AudioPlayback`), ADR-0520 (cinematics), ADR-0561 (morph targets)

## Context
Characters should speak in play and in cinematics. Nothing may require an API key, and the engine ships no trained models. M25a first planned this work, and M24 now owns it.

## Decision
1. **The viseme set is MPEG-4's** (ISO/IEC 14496-2): 14 mouth shapes and rest.
2. **Two text files.** `.face.ron` maps visemes, expressions, blinks and eyes to one model's shapes and bones. `.viseme.ron` holds a spoken line's timing and can be edited by hand.
3. **Intent is simulated; the face is presentation.** `Face` and `Speaking` are hashed and can be replicated. The shapes they produce are never hashed, and servers don't compute them.
4. **The mouth follows `AudioPlayback.position`**, not a clock of its own.
5. **Lip sync is made ahead of time by rules:** published letter-to-sound rules, a project lexicon, and an alignment of the expected sounds to simple features of the recording. Results are the same on every platform.
6. **Better aligners are plugins** that write the same file.
7. **English first.** Languages are data.

## Alternatives
- **Loudness only:** easy, but lips don't close on "m" and "p".
- **A bundled speech model:** better timing, but large, hard to keep identical across platforms, and against the lean default build. Fine as a plugin.
- **Lip sync at run time:** costs every player for a result that could be made once and corrected by hand.

## Consequences
- M25a's dialogue lines and cinematics refer to `.viseme.ron` tracks.
- Mouths driven only by bones are not supported yet.
- Quality is judged by the author on real lines, not by a number alone.
