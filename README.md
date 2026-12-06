# scriptures

[english →](README.en.md)

локальная правка грамматики и перевод выделенного текста для omarchy. выдели фразу, нажми хоткей и получи результат рядом с текстом. выделение обрабатывается на твоём компьютере.

| хоткей | действие |
| --- | --- |
| `Super+Ctrl+Shift+G` | исправить грамматику на исходном языке |
| `Super+Ctrl+Shift+T` | перевести между русским и английским |

![окно результата перевода](docs/preview.png)

[скриншот настроек](docs/settings.png)

## как пользоваться

- **читаешь статью:** выдели предложение и вызови перевод. scriptures может учесть до двух соседних предложений из того же абзаца, но переводит только выделенное.
- **пишешь сообщение:** выдели черновик и вызови правку. если приложение сообщает, что поле редактируется, рядом с результатом будет исходник. нажми «скопировать результат» и вставь его сам. scriptures не печатает и не вставляет текст в чужие окна.
- **нужен другой язык:** добавь `--to French` к команде перевода. результат можно закрыть крестиком или правым кликом.

открой scriptures в меню приложений или запусти `scriptures --settings`. режим «для большинства случаев» использует повторный проход только при обнаружении проблем с проверяемыми деталями. быстрый делает один запрос, продвинутый всегда сверяет черновик.

## установка

нужны omarchy с hyprland, rust с поддержкой edition 2024 и `std::fs::File::try_lock`, gtk4, gtk4-layer-shell, at-spi, wl-clipboard, curl, пользовательский systemd и `llama-server` с поддержкой unix-сокетов и qwen3.5.

```sh
cargo build --release --locked
install -Dm755 target/release/scriptures ~/.local/bin/scriptures
install -Dm644 share/scriptures.desktop ~/.local/share/applications/scriptures.desktop
install -Dm644 share/scriptures.svg ~/.local/share/icons/hicolor/scalable/apps/scriptures.svg
install -Dm644 share/scriptures-model.service ~/.config/systemd/user/scriptures-model.service
systemctl --user daemon-reload
```

сохрани [`Qwen3.5-2B-Q4_K_M.gguf`](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF) в `${XDG_DATA_HOME:-$HOME/.local/share}/scriptures/`. файл весов в репозиторий не входит. проверь, что клавиши свободны, добавь строки из [примера привязок](share/bindings.lua) к своему конфигу hyprland и перечитай его командой `hyprctl reload`.

интерфейс по умолчанию английский. для русского создай пользовательскую настройку:

```sh
mkdir -p "${XDG_CONFIG_HOME:-$HOME/.config}/scriptures"
printf 'ru\n' > "${XDG_CONFIG_HOME:-$HOME/.config}/scriptures/language"
```

## примеры из терминала

```sh
printf '%s\n' 'i dont know what time the meeting starts' | scriptures --grammar --stdin
printf '%s\n' 'мне нужно перенести встречу.' | scriptures --translate --to English --stdin
```

## границы

при хоткее программа читает выделение через интерфейс доступности. если приложение не отдаёт точные границы выделения, scriptures не подставляет старый текст из буфера обмена: используй `--stdin` или выдели более короткий фрагмент. распознанные поля паролей пропускаются. chromium может потребоваться `--force-renderer-accessibility`.

запросы к модели идут через локальный unix-сокет, без облака. scriptures не хранит историю выделений и не записывает результат в буфер, пока ты сам не нажмёшь копирование. небольшая модель иногда ошибается, особенно с идиомами и неоднозначным контекстом: проверь смысл перед вставкой.

`cargo test --locked` запускает тесты кода. они не гарантируют качество каждого ответа модели.
