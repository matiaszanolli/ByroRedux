# Legal notice

ByroRedux is an independent, open-source game engine. Its aim is interoperability: to let
people load the data of games they already own on a new engine, with Linux as the first
platform. This page describes the project. It is not legal advice, and it grants no rights
beyond those in [LICENSE](LICENSE) and the third-party licences below.

## No affiliation

ByroRedux is not affiliated with, authorised, sponsored or endorsed by ZeniMax Media Inc.,
Bethesda Softworks, Bethesda Game Studios, Microsoft, or the owner of any other product
named in this repository.

*The Elder Scrolls*, *Oblivion*, *Skyrim*, *Fallout*, *Starfield*, *Creation Engine*,
*Creation Kit* and related names are trademarks or registered trademarks of ZeniMax Media
Inc. or its affiliates. *Gamebryo*, *Havok*, *Scaleform*, *Bink* and all other product names
are trademarks of their respective owners. The names are used only to say which games, file
formats and tools ByroRedux works with.

## Game content

- ByroRedux does not distribute any game's archives, plugins, meshes, textures, audio or
  video. To use it with a game you need your own installed copy of that game.
- All game content remains the property of its rights holders. ByroRedux's MIT licence does
  not cover it.
- Screenshots in this repository show content from the games, to document what the engine
  renders. That content belongs to its rights holders.
- The test scripts in [`docs/r5/source/`](docs/r5/source/) were written for this project. One
  keeps the name, property names and calls of a game script, so that the engine's recognizer
  for it can be tested.
- ByroRedux includes no executable code copied from any game and no decompiler output from a
  game executable. Some of its behaviour, default values and text strings were determined from
  game executables, by the project's own analysis or by community reverse engineering.
  ByroRedux includes no means of bypassing a game's copy protection or licence checks.

## Scope of the clean-room claim

ByroRedux as a whole is **not** a clean-room implementation. The clean-room claim covers only
the Bink 2 video and Bink Audio decoders (`crates/bink2`, `crates/binkaudio`), under the
rules, and with the disclosures, in [docs/clean-room-decoders.md](docs/clean-room-decoders.md),
and the compiled Papyrus reader and decompiler (`crates/pex`), under the rules, and with the
disclosures, in [docs/clean-room-pex.md](docs/clean-room-pex.md).

## Third-party material

ByroRedux's licence is MIT. The repository also contains or builds third-party material under
other licences, which stays under those licences. See
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), the licence files under
[`third_party/`](third_party/) and [`assets/fonts/`](assets/fonts/), and the
[Acknowledgements](README.md#acknowledgements) in the README.

## Rights holders

If you believe something here infringes your rights, please contact the project before filing
a takedown notice. Open an issue at
<https://github.com/matiaszanolli/ByroRedux/issues> with "Legal" in the title, saying:

1. what you own, and who you are or whom you act for;
2. which files, commits or releases you mean; and
3. what you are asking for.

We want to hear about real problems, and will remove or replace material that is shown to
infringe. Asking us first does not give up any right or remedy you have.

## Contributors

Do not submit:

- files from any game, or assets extracted or converted from one;
- decompiled or disassembled game code;
- leaked, confidential or NDA-covered source code, SDKs or documentation, or anything
  derived from them; or
- code under a licence that is not compatible with the file you are putting it in.

By contributing you confirm that you have the right to submit your work under the
repository's licence.
