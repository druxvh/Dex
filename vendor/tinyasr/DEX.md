# TinyASR in Dex

Speech recognition by Telegram, from <https://github.com/dkaraush/tinyasr>, commit `c2e03f26` of 2026-12-29,
under the Apache License 2.0 (`LICENSE`). Only `src` is here. The repository has 1.3 GB of models in its history,
which cargo would fetch for a dependency on it, and the version on crates.io can't expect names.

What is different, each marked with "for Dex" in the code:

- `Models::recognize` (`src/lib.rs`) hears one clip in a single pass. Dex has found the speech by then.
- `ContextGraph::from_phrases` (`src/context.rs`) knows a phrase in the pieces of the language as well. Names had
  no effect in Spanish, Italian and Portuguese before.

To take a newer version, read its diff first, copy `src` and make these changes again. The models are fetched when
somebody picks a language. Which ones, and their checksums, is in `crates/dex-core/src/tongue.rs`.
