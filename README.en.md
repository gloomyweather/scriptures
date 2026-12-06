# scriptures

[← русский](README.md)

local grammar correction and translation for selected text on omarchy. select a sentence, press a shortcut, and read the result next to the source. inference runs on your computer.

| shortcut | action |
| --- | --- |
| `Super+Ctrl+Shift+G` | correct grammar in the original language |
| `Super+Ctrl+Shift+T` | translate between english and russian |

![translation result panel](docs/preview.png)

[settings screenshot](docs/settings.png)

## how to use it

- **reading an article:** select a sentence and translate it. scriptures can use up to two nearby sentences from the same paragraph for context, but translates only the selection.
- **writing a message:** select your draft and run grammar correction. where the app exposes an editable field, the preview shows the original alongside the result. copy the result and paste it yourself. scriptures does not type or paste into other windows.
- **choosing a language:** pass `--to French` to the translation action. close the result using the close button or a right-click.

open scriptures in the app menu or run `scriptures --settings`. balanced mode retries when a checkable detail changes. fast mode makes one request; advanced mode always reviews its draft.

## install

requires omarchy with hyprland, rust with edition 2024 and `std::fs::File::try_lock` support, gtk4, gtk4-layer-shell, at-spi, wl-clipboard, curl, user systemd, and a `llama-server` build with unix socket and qwen3.5 support.

```sh
cargo build --release --locked
install -Dm755 target/release/scriptures ~/.local/bin/scriptures
install -Dm644 share/scriptures.desktop ~/.local/share/applications/scriptures.desktop
install -Dm644 share/scriptures.svg ~/.local/share/icons/hicolor/scalable/apps/scriptures.svg
install -Dm644 share/scriptures-model.service ~/.config/systemd/user/scriptures-model.service
systemctl --user daemon-reload
```

place [`Qwen3.5-2B-Q4_K_M.gguf`](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF) in `${XDG_DATA_HOME:-$HOME/.local/share}/scriptures/`. weights are not part of this repository. check that the shortcuts are free, then add the [example bindings](share/bindings.lua) to your hyprland config and run `hyprctl reload`.

the interface defaults to english. to use russian:

```sh
mkdir -p "${XDG_CONFIG_HOME:-$HOME/.config}/scriptures"
printf 'ru\n' > "${XDG_CONFIG_HOME:-$HOME/.config}/scriptures/language"
```

## terminal examples

```sh
printf '%s\n' 'i dont know what time the meeting starts' | scriptures --grammar --stdin
printf '%s\n' 'мне нужно перенести встречу.' | scriptures --translate --to English --stdin
```

## limits

shortcuts read the selection through the accessibility interface. if the app does not expose an exact selection, scriptures does not fall back to stale clipboard text: use `--stdin` or select a smaller passage. recognized password fields are skipped. chromium may need `--force-renderer-accessibility`.

model requests stay on a local unix socket. scriptures keeps no selection history and only writes the result to the clipboard when you ask it to copy. the small model can get idioms or ambiguous sentences wrong, so check the result before pasting.

`cargo test --locked` runs the code checks. it does not guarantee every model response is correct.
