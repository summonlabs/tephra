# <img src="docs/icon.png" width="36" alt=""> Tephra

**The coding harness for [Basalt](https://github.com/jesdga95/basalt).** Bare bones, plus the parts Basalt users actually need.

Code with a model on your own GPU, and talk to it if you like. Tephra is a small, fast window for 64-bit Windows 10 and 11.

![The start screen](docs/start.png)

## Why

A local model has to read a whole session before it answers. If a harness changes something early in it, Basalt has to
read everything after that again, and a long session can take minutes. Tephra is built around that.

- **It keeps Basalt's cache.** Compaction starts exactly like the session did, so Basalt reuses what it has already read.
- **It shows what is happening.** Writing speed, cache, context and prefill are always at the bottom left, and prefill
  counts up while a prompt is read.
- **It checks its own work.** A second session looks over finished work and sends it back if something is missing.
- **It updates with care.** A new Codex is tried on your own model first. Tephra switches only if it passes.
- **It listens.** Press Ctrl+M or Ctrl+D and talk. Speech becomes text on your PC, on the processor, so the GPU stays with Basalt.

## Download

Get the installer from the [latest release](https://github.com/summonlabs/tephra/releases/latest). It is not signed, so
Windows names an unknown publisher.

1. Start Basalt with a model. Tephra looks for it at `http://127.0.0.1:8080`; Settings has a box for another address.
2. Open Tephra. It uses the Codex you already have, or fetches one if you have none.
3. Pick a folder, or none, and say what you want.

There is no model picker. Tephra uses whatever Basalt has loaded.

## See where the context goes

Click the numbers at the bottom left. The panel shows what fills the session, what each request cost, how much was
reused, and totals over all sessions.

![The Context panel beside a finished request](docs/context.png)

## See every change

Each request lists the files it changed. Pages that you are building open in a preview beside the chat.

![A new file in the Changes panel](docs/changes.png)

## Talk instead of typing

Press Ctrl+M or Ctrl+D, or the mic, to start, and again to stop. The words appear as you speak, and nothing is sent until you send
it. Esc throws them away.

Press Ctrl+H, or the button beside the mic, to talk hands-free: the mic stays on and each message is sent when you pause, a little later if you stop in the middle of a sentence. Press Ctrl+H again, or End, to stop. The voice model is
[Cohere Transcribe 2 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano), which Tephra downloads once
(528 MB). It writes 14 languages and uses the one Windows is set to.

![Words appearing in the message box while listening](docs/voice.png)

The pictures show a real session with
[Muse Glimmer 1.5 30B](https://huggingface.co/SummonGovernance/Muse-Glimmer-1.5-30B-abliterated-short-thinking-Basalt)
on an RTX 5090.

## Good to know

| | |
| --- | --- |
| Permissions | Ask first, Auto (works in the folder without asking) or Full |
| While it works | Enter steers it, Tab queues a message for after, Esc stops it |
| Chat view | From answers only to every step, in Settings |
| Compaction | Set it by percentage or by tokens |
| Context length | Set it in Settings; Basalt uses it from its next start |
| Export | Saves a session as readable text or as Codex's full log |
| No folder | New files go in their own folder under `Documents\Tephra` |

Your own Codex and its settings are never changed.

## Building

You need [Rust](https://rustup.rs) 1.93 or later, Node.js 22 or later, CMake, and the C++ build tools and Windows SDK from
Visual Studio.

```powershell
npm install
./build-release.ps1
```

The installer ends up in `src-tauri/target/release/bundle/nsis`. `npm run tauri dev` starts a copy that changes as you edit.

`npm test` drives the window off the screen, with its own data, against a stand-in for Basalt. It needs no model and takes
about three minutes. `node tests/run.mjs chat settings` runs only the parts named.

## Built on

- The open-source [Codex](https://github.com/openai/codex) engine, which runs as a separate program
- [OpenCode](https://github.com/anomalyco/opencode)'s interface kit and the look of its window
- The idea of a separate checker from ZCode
- The design of [dsh-context](https://github.com/bowenliang123/dsh-context) for the Context panel; the code is Tephra's own
- [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) for speech
- Anthrosevka Mono by Nan Xiao, for code

The volcano is the Fissure 8 cone at Kīlauea on 28 June 2018, photographed by the United States Geological Survey.

## License

[MIT](LICENSE). The work of others is listed in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Tephra is a separate project, not made or endorsed by Basalt, OpenAI, OpenCode, Z.ai or Cohere.
