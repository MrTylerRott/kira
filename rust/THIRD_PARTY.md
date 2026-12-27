# Чужой код, идеи и модели

Тексты лицензий библиотек Rust — в `LICENSES-RUST.txt` рядом. Готовая программа содержит espeak-ng (внутри библиотеки sherpa-onnx), которая распространяется под GPL-3.0. Исходный код «Киры» — тоже под GPL-3.0 или новее.

| Источник | Лицензия | Что использовано |
|---|---|---|
| [OpenUltron](https://github.com/codeWithNitish01/OpenUltron) `56ff703` | Apache-2.0 | Переработанный код: чтение окна одним кэшированным запросом UI Automation, перевод фокуса, остановка по Esc и мыши. Идеи: построчные команды модели, рискованные кнопки, Enter в полях сообщений |
| [Freefall](https://github.com/walidboulanouar/freefall) `e96ce3e` | MIT | Идеи: быстрые команды до модели, запрет печати в терминал, решение по реальному имени элемента. Код не копировался |
| [Clover](https://github.com/joinhackyard/clover) `845d582` | MIT | Идеи: разговор без повторения имени, карточка подтверждения, «молчание — нет». Код не копировался |
| [DeskDive](https://github.com/lymvista/DeskDive) `c170234` | MIT / Apache-2.0 | Идеи: отделение ОС от логики, модель не может подтвердить собственное действие. Код не копировался |
| [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) 1.13.8 | Apache-2.0 | Движок речи |
| [GigaAM v4](https://github.com/salute-developers/GigaAM) | MIT | Распознавание русской речи |
| [Silero VAD](https://github.com/snakers4/silero-vad) | MIT | Определение речи |
| [Piper ru_RU-dmitri](https://github.com/rhasspy/piper) | модель: данные CC0 | Мужской голос |
| [Supertonic 3](https://huggingface.co/Supertone/supertonic-3) | код MIT, модель OpenRAIL-M (есть запреты на вредное использование) | Женские голоса; скачиваются отдельно, в архив не входят |
| [Kokoro 82M v1.0](https://huggingface.co/hexgrad/Kokoro-82M) | Apache-2.0 | Английские голоса; скачиваются отдельно |
| [espeak-ng](https://github.com/espeak-ng/espeak-ng) | GPL-3.0-or-later | Фонетика; код собран внутрь библиотеки sherpa-onnx, данные скачиваются вместе с голосом |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) b13665 | MIT; в составе libomp, Apache-2.0 с исключением LLVM | Запускает лёгкую модель; скачивается отдельно, в архив не входит |
| [Qwen3.5-4B](https://huggingface.co/unsloth/Qwen3.5-4B-GGUF), сборка Q4_K_M от Unsloth | Apache-2.0 | Лёгкая модель; скачивается отдельно по согласию, в архив не входит |
| [Strata](https://github.com/Niko1221/Strata) `b931c30` | MIT | Вид окна: палитра, карточки, расположение разделов; значки `icons.svg`. Шрифт GT Walsheim сюда не входит |
| [Замеры llama.cpp Vulkan](https://github.com/ggml-org/llama.cpp/discussions/10879) | открытое обсуждение | Скорости видеокарт, по которым считается оценка |
| [Tauri](https://github.com/tauri-apps/tauri) 2 | MIT / Apache-2.0 | Окно программы |
| [Preact](https://github.com/preactjs/preact) и [htm](https://github.com/developit/htm) 3.1.1 | MIT и Apache-2.0 | Обновление содержимого окна |
| [Vosk TTS](https://github.com/alphacep/vosk-tts) ru 0.10 multi, сборка [vlapky](https://huggingface.co/vlapky/vosk-tts-ru-0.10-webgpu-fp16) | Apache-2.0 | Живые голоса и словарь произношений; порядок сборки входов перенесён на Rust. Скачиваются отдельно |
| [ruBert-base](https://arxiv.org/abs/2309.10931), SberDevices | Apache-2.0 | Интонация живых голосов; скачивается вместе с ними |
| [RUAccent](https://github.com/Den4ikAI/ruaccent) | MIT | Ударения в омографах и буква «ё»; модели и словари скачиваются вместе с голосом |
| [OpenRussian](https://en.openrussian.org/), выгрузка [russian-dictionary](https://github.com/Badestrand/russian-dictionary) | CC BY-SA 4.0 | Сверка ударений: `crates/core/data/stress.txt` собран по ней и распространяется на тех же условиях |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) 1.28 и [ort](https://github.com/pykeio/ort) | MIT; MIT / Apache-2.0 | Расчёты голоса и речи |
| [WeSpeaker](https://github.com/wenet-e2e/wespeaker) voxceleb ResNet34-LM | веса CC-BY-4.0 | Узнавание голоса хозяина; скачивается, только если включено |
| [pdf-extract](https://github.com/jrmuizel/pdf-extract), [rust-stemmers](https://github.com/CurrySoftware/rust-stemmers) | MIT | Вопросы по файлам: текст PDF и основы слов |
| [macmon](https://github.com/vladkens/macmon) | MIT | Мощность, температура и частоты чипа Apple |
| [zbus](https://github.com/z-galaxy/zbus), [futures-util](https://github.com/rust-lang/futures-rs), [async-io](https://github.com/smol-rs/async-io) | MIT; MIT / Apache-2.0 | Linux: D-Bus — чтение окон через AT-SPI, музыка, питание, папки |
| [x11rb](https://github.com/psychon/x11rb), [arboard](https://github.com/1Password/arboard) | MIT / Apache-2.0 | Linux: окна, мышь и клавиши в X11; буфер обмена |
| [secret-service](https://github.com/open-source-cooperative/secret-service-rs) | MIT / Apache-2.0 | Linux: ключи в связке ключей системы |
| [ksni](https://github.com/iovxw/ksni) | Unlicense | Linux: значок у часов |
| [Claude Code](https://claude.com/claude-code) | условия Anthropic | Не входит в программу. «Кира» вызывает экземпляр, установленный человеком, а если его нет — по кнопке «Войти» скачивает неизменённый с сайта Anthropic и сверяет контрольную сумму |
| [cryptocurrency-icons](https://github.com/spothq/cryptocurrency-icons) | CC0-1.0 | Логотипы валют на странице донатов |
| [ring](https://github.com/briansmith/ring), [zstd](https://github.com/gyscos/zstd-rs) | Apache-2.0 / ISC; MIT / BSD | Проверка подписи входа в ChatGPT; распаковка программы входа Claude |
| [DB-IP Lite Country](https://db-ip.com/db/download/ip-to-country-lite), 2026-12 | CC BY 4.0 | База стран по IP-адресу, сжатая в свой вид; [IP Geolocation by DB-IP](https://db-ip.com). Раз в месяц скачивается новая |
| [country-flag-icons](https://gitlab.com/catamphetamine/country-flag-icons) 1.6.20 | MIT | Флаги стран, собранные в одну картинку |
| [system-configuration](https://github.com/mullvad/system-configuration-rs), [libc](https://github.com/rust-lang/libc), [windows](https://github.com/microsoft/windows-rs) | MIT / Apache-2.0 | События сети и настройки прокси системы |
| [tauri-plugin-notification, tauri-plugin-global-shortcut, tauri-plugin-dialog, tauri-plugin-updater](https://github.com/tauri-apps/plugins-workspace) | MIT / Apache-2.0 | Уведомления системы, сочетание клавиш, выбор файлов, обновление |
| Официальные списки стран [Anthropic](https://www.anthropic.com/legal/supported-regions), [OpenAI](https://developers.openai.com/api/docs/supported-countries), [Google](https://ai.google.dev/gemini-api/docs/available-regions) | сведения со страниц поставщиков от 27.12.2026 | Настройка «Учитывать официальные регионы» |
| Остальные библиотеки Rust | MIT, Apache-2.0 и совместимые | Список — в `Cargo.lock` |

Языковые модели скачиваются с Hugging Face по нажатию кнопки; лицензия каждой указана в окне.

## Лицензия MIT (Strata)

MIT License

Copyright (c) 2026 Niko1221 and the Strata contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
