<p align="center"><img src="rust/app/ui/logo.png" width="96" height="96" alt=""></p>
<h1 align="center">Kira</h1>
<p align="center">A voice assistant for your computer: macOS, Windows, Linux.<br><b>English</b> · <a href="#кира">Русский</a> · <a href="https://github.com/MrTylerRott/kira/releases/latest">Download</a></p>

**In short.** You say “Kira, open the calculator”, and it opens. Kira presses buttons, types text, answers questions about your files and talks to the AI model you choose: one running on your computer, your ChatGPT or Claude plan, or a cloud service by key. Speech is recognised on your computer. Kira is free, open source and has no telemetry.

![Kira window](docs/img/kira-en.webp)

## Contents

1. [What Kira can do](#what-kira-can-do)
2. [Download](#download)
3. [Install on a Mac](#install-on-a-mac) · [macOS says the app cannot be checked](#macos-says-the-app-cannot-be-checked)
4. [Install on Windows](#install-on-windows)
5. [Install on Linux](#install-on-linux)
6. [First start](#first-start)
7. [Connect a model](#connect-a-model)
8. [What to say](#what-to-say)
9. [AI Connection Guard](#ai-connection-guard)
10. [Privacy](#privacy)
11. [Updates](#updates)
12. [If something does not work](#if-something-does-not-work)
13. [Build from source](#build-from-source)
14. [Licence](#licence)
15. [Support the project](#support-the-project)

## What Kira can do

**Control the computer.** Open and close programs, sites, folders and files. Press buttons, choose menu items, type text and use keyboard shortcuts in the window in front of you. Change volume, take screenshots, set timers. Quick commands work without any model.

**Control music in any program.** “Turn off the music” pauses what is playing, whichever window is in front. “Play Yesterday on Spotify” finds that song and checks that it really started.

**Change settings and answer questions about the computer.** “Turn off the firewall”, “how much disk space is left?”, “empty the recycle bin”, “which programs load the processor?” You allow computer control once. Before anything risky Kira warns you and shows the exact command; your system then asks for administrator rights itself, and Kira cannot answer for you.

**Do tasks in several steps.** “Open the browser, find the weather for tomorrow and tell me if I need an umbrella.” Kira looks at the window, decides on the next step and tells you the result. Sending a message, deleting and paying always need your confirmation.

**Answer questions**, aloud or as text on the screen, in Russian or English. Say “stop” at any moment, even while she is talking.

**Guard your connections to AI services.** If you use cloud models through a VPN or only from certain countries, turn on [AI Connection Guard](#ai-connection-guard). It is off until you enable it, and then it:

- blocks Kira’s requests when the VPN drops or the country or network breaks your rules, and lets them through again when everything is in order;
- lets you allow or block countries, trust your own networks and set separate rules for each service;
- can answer with a model on your computer while the cloud is blocked;
- stops all AI connections at once with the emergency stop: a button, a voice command or a shortcut;
- shows what was blocked and why, without personal data in the log.

**Extra abilities**, each switched on separately:

| Ability | What it does |
|---|---|
| AI Connection Guard | Stops requests to AI services when the VPN drops or the country or network is not one you allowed |
| Computer control | Changes settings, manages programs and services, runs system commands when you ask |
| Your own commands | One phrase opens programs, folders and sites and runs any commands in order |
| Reminders and alarms | For any day and hour, with repeats. They survive a restart |
| Memory about you | Remembers what you asked her to remember |
| Dictation | Types what you say where the cursor is, with punctuation |
| Selected text | Translate, shorten, fix mistakes or answer politely, in any program |
| Questions about your files | Finds the answer in Word, Excel, PowerPoint, PDF and text files from folders you choose |
| Sight | Looks at a picture of the window: “What is this error?” |
| Recognise my voice | Listens only to you and ignores the TV and other people. “Stop” works for everyone. A convenience, not a lock: one short word in a similar voice may get through |
| Undo | Puts back windows, volume, typed text and files changed by the last request |
| Game mode | Frees video memory while you play |

**Run AI models on your computer.** Kira looks at your hardware, suggests a model that will answer quickly, downloads it and runs it. Models already loaded in Ollama or LM Studio work too.

**Speak naturally.** 8 Russian and 8 English voices: English text inside a Russian answer is read by the English voice. If a Russian word is stressed wrongly, correct her once and she remembers.

## Download

Everything is on the [latest release](https://github.com/MrTylerRott/kira/releases/latest) page. Choose one file:

| Your computer | File |
|---|---|
| Mac with an Apple chip (M1 and newer) | `Kira_…_macos_apple-silicon.dmg` |
| Mac with an Intel processor | `Kira_…_macos_intel.dmg` |
| Windows 10 or 11, 64-bit (most computers) | `Kira_…_windows_x64-setup.exe` |
| Windows 10, 32-bit | `Kira_…_windows_x86-setup.exe` |
| Windows 11 on ARM (Snapdragon) | `Kira_…_windows_arm64-setup.exe` |
| Ubuntu 22.04 or newer, Debian 12 or newer, 64-bit | `Kira_…_linux_x64.deb` |
| Other 64-bit Linux | `Kira_…_linux_x64.AppImage` |
| Linux on ARM64 | `Kira_…_linux_arm64.deb` or `.AppImage` |

Not sure which Mac you have? Apple menu → **About This Mac**: it says either “Chip Apple M…” or “Processor Intel”. On Windows: **Settings → System → About → System type**.

You need macOS 13 or newer, about 1 GB of disk space and an internet connection for the first start: speech recognition and the voice are downloaded once, about 0.6 GB.

What differs between systems:

| | Models run by Kira herself | Control of other windows |
|---|---|---|
| Mac, Apple chip | yes | yes |
| Mac, Intel | no: use a cloud model, Ollama or LM Studio | yes |
| Windows x64, ARM64 | yes | yes |
| Windows, 32-bit | no: use a cloud model | yes |
| Linux x64 | yes | in X11 sessions; in Wayland only some buttons and text fields |
| Linux ARM64 | on Ubuntu 24.04, Debian 13 and newer | the same |

A 32-bit Linux build does not exist: Ubuntu no longer ships for such computers, and the libraries Kira needs are not built for them.

## Install on a Mac

1. Open the downloaded `.dmg` file.
2. Drag the Kira icon onto the **Applications** folder. If an older version is there, quit it first and agree to replace it.
3. Open **Applications** and double-click **Kira**.
4. The first time, macOS says it cannot check the app. This is expected: go to the next section. You do it once.

### macOS says the app cannot be checked

The message reads like “Apple could not verify ‘Kira’ is free of malware”. Kira is not signed with a paid Apple certificate, so macOS asks you to decide yourself.

1. In the message click **Done** (on macOS 13 and 14 the button is **Cancel** or **OK**). Do **not** click **Move to Trash**.
2. Open the Apple menu  → **System Settings**.
3. In the list on the left click **Privacy & Security**.
4. Scroll down to the **Security** heading. You will see “‘Kira’ was blocked to protect your Mac”. Click **Open Anyway** next to it.
5. Confirm with your password or Touch ID.
6. The message appears again. Click **Open Anyway**.

Kira opens, and from now on it starts with an ordinary double-click.

| What you see | What to do |
|---|---|
| There is no **Open Anyway** button | Start Kira from **Applications** once more and return to the settings at once: the button is shown for about an hour after an attempt |
| “Kira is damaged and can’t be opened” | The download was cut short. Delete the file and download it again from the release page |
| The Mac belongs to a company or school | The administrator may have turned this off. Ask them |

Download Kira only from this repository. On the release page GitHub shows a SHA-256 checksum next to every file; you can compare it with yours.

Apple’s own explanation: [Safely open apps on your Mac](https://support.apple.com/en-us/102445).

### Permissions

Kira asks for three permissions in her own window. Click **Allow** next to each:

- **Microphone**, to hear you.
- **Accessibility**, to read windows, press buttons and type. Turn Kira on in the list that opens.
- **Screen Recording**, only for questions about a picture on the screen. Turn it on and reopen Kira.

If the microphone is already on in the settings but Kira still asks, click **Ask again** next to it.

## Install on Windows

1. Run the downloaded `setup.exe`. Administrator rights are not needed.
2. If a blue window says “Windows protected your PC”, click **More info**, then **Run anyway**. The program has no paid Microsoft signature.
3. Click **Next** until it finishes. An older version is updated, your settings stay.

## Install on Linux

**Ubuntu, Debian:** in the folder with the downloaded file run

```bash
sudo apt install ./Kira_*_linux_*.deb
```

**Other systems:** make the AppImage executable and run it:

```bash
chmod +x Kira_*_linux_*.AppImage
./Kira_*_linux_*.AppImage
```

To let Kira control other programs, choose an **X11 (Xorg)** session. In Ubuntu 22.04 and 24.04, click your name on the login screen, then the gear in the corner, and choose **Ubuntu on Xorg**.

Wayland does not let any program use the keyboard and mouse or move windows of others. Speech, answers, opening programs and sites work there. Keyboard shortcuts, moving windows, screenshots and stopping Kira with Esc or the mouse do not. To stop her, say “stop”.

Linux support is new in 1.7.0. It was tested on Ubuntu 22.04 and 24.04 in X11 on test machines, not yet on many real computers. If something is wrong, please [report it](https://github.com/MrTylerRott/kira/issues/new/choose).

## First start

1. Wait until the voice and speech recognition are downloaded. Progress is shown in the window.
2. Say “Kira, open the calculator”. The circle on the screen lights up when she hears you.
3. Quick commands already work. For conversation and tasks, connect a model.

## Connect a model

One is enough. You can change it at any time.

| If you… | Do this |
|---|---|
| already pay for **ChatGPT** (Plus or Pro) | **Settings → Subscription models → ChatGPT → Sign in**. Sign in with your browser, return and click **Use** |
| already pay for **Claude** (Pro, Max or Ultra) | The same place, **Claude → Sign in**. Kira downloads Anthropic’s Claude Code herself, about 130 MB |
| want it **free, without downloads** | **Models → Online**: Groq or Google Gemini. You need only a free key |
| do not want your words to **leave the computer** | **Models → Download**. Kira suggests what suits your hardware |
| use **Ollama** or **LM Studio** | **Models → Online → Your own server** |

OpenAI, Claude, Gemini, OpenRouter, DeepSeek, xAI, Mistral, Groq and Z.ai are connected by key. Step-by-step instructions for each are in the **Help** section of the program.

To check, say: “Kira, which model are you running on?”

## What to say

Start with the name; during a conversation it can be left out.

| Say | What happens |
|---|---|
| “Open Telegram”, “Close the window” | Programs and windows |
| “Set the volume to 30”, “Turn it down by 10 percent”, “Next track” | Sound and music |
| “Set a timer for ten minutes” | Timer |
| “Find a pancake recipe” | Web search |
| “Press Save”, “Scroll down” | The window in front of you |
| “Type: I will be there at six” | Typing |
| “Remind me tomorrow at nine to call mum” | Reminder |
| “Think it through: what should I pack for a week in the mountains?” | The stronger model answers |
| “Ударение в слове договор на последний слог” | Remembers the stress of a Russian word |
| “Stop”, “Cancel” | She stops at once |

## AI Connection Guard

A built-in guard for connections to AI services. It watches the network and blocks Kira’s requests when your rules are broken: the VPN has dropped, the country or network has changed. A model on your computer can answer instead. There is an emergency stop, rules for each service, trusted networks and an activity log without personal data.

It controls Kira and the programs she starts. It is not a VPN or a system firewall. Read more: [overview](docs/ai-connection-guard/overview.md), [getting started](docs/ai-connection-guard/getting-started.md), [modes](docs/ai-connection-guard/protection-modes.md), [known limitations](docs/ai-connection-guard/known-limitations.md).

## Privacy

- Speech is recognised and spoken on your computer. Sound is not recorded and is not sent anywhere.
- With a model on your computer, your requests stay there.
- With a cloud model, that company receives your requests and, while doing a task, the text and buttons of the open window, the names of open programs, the songs and videos that are playing or paused, the volume and the output of system commands. If **Sight** is on, also a picture of the window. Kira warns you before it is switched on.
- Keys and the ChatGPT sign-in are kept in the protected storage of your system. The Claude plan sign-in is kept by the Claude Code program itself.
- “That's wrong” saves your request and what Kira did in a file on your computer. She never sends it; you can view, copy or delete it in **Features**.
- There is no telemetry, analytics or advertising. Kira herself goes online for models, updates, and the network check if you turned the guard on.

## Updates

Kira checks for a new version at start and four times a day. When there is one, a red **1** appears next to **Updates** in the window. Click **Update**: she downloads the file, checks its signature and reopens. Settings, memory and models are kept. Nothing is installed without your click.

On Linux, a `.deb` update asks for your password. If the button does not work, download the new file from the release page and install it the same way.

## If something does not work

- **She does not hear me.** Settings → Voice → Microphone: the bar should move when you speak. Choose another microphone if it does not.
- **She hears but does not do anything.** Settings → Check → **Check** shows what is wrong. On a Mac, look at the Accessibility permission.
- **She answers slowly.** Choose a smaller model or a cloud one.

Still wrong? Click **Report a bug** at the bottom left of the window. Kira opens a filled-in page on GitHub; you check it and send it yourself. You need a free GitHub account. Vulnerabilities: see [SECURITY.md](SECURITY.md).

## Build from source

You need Rust, the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) and the Tauri CLI. The speech libraries are downloaded with the `sherpa-onnx` package and must be copied next to the program; the exact steps for every system are in [`.github/workflows`](.github/workflows).

```bash
cd rust
cargo test -p kira-guard -p kira-core
cargo build --release -p kira-core   # downloads the speech libraries
# copy them to app/dll as the workflow files do, then:
cd app && cargo tauri build
```

| Folder | |
|---|---|
| `rust/crates/core` | Assistant: speech, commands, models, connections |
| `rust/crates/guard` | AI Connection Guard as a separate library |
| `rust/app` | Window, tray, integration with macOS, Windows and Linux |
| `rust/crates/dev` | Development server that shows the window in a browser |

## Licence

[GPL-3.0-or-later](LICENSE). You may use, study, change and share Kira. Whoever passes on a changed version must publish its source under the same licence, so nobody can turn it into a closed product. The name Kira and the logo are not covered: a changed version needs its own. Details: [COPYRIGHT.md](COPYRIGHT.md). Components of other authors: [THIRD_PARTY.md](rust/THIRD_PARTY.md).

## Support the project

Kira is free. If she is useful to you, you can support her development. Send only through the network shown: a transfer in another network is lost.

| Currency | Network | Address |
|---|---|---|
| USDT | Tron (TRC20) | `TWTWcsfBA832pvJd1onKD3xeA4f1Ff2DNK` |
| USDT, USDC, ETH | Ethereum (ERC20) | `0x9e39F1aaBFf8Eb654eea6424959CE16e0495215D` |
| USDT, BNB | BNB Chain (BEP20) | `0x9e39F1aaBFf8Eb654eea6424959CE16e0495215D` |
| Bitcoin | Bitcoin | `bc1py6mx9fzz6ey92m0ywzrd5qxqrnkldg8gxfdn73hwcm4uwd8rsrzq8esgha` |

---

# Кира

<p><a href="#contents">English</a> · <b>Русский</b> · <a href="https://github.com/MrTylerRott/kira/releases/latest">Скачать</a></p>

**Коротко.** Вы говорите «Кира, открой калькулятор», и он открывается. Кира нажимает кнопки, печатает, отвечает на вопросы по вашим файлам и разговаривает через ту модель, которую вы выберете: на вашем компьютере, по подписке ChatGPT или Claude или через интернет по ключу. Речь распознаётся на вашем компьютере. Кира бесплатная, с открытым кодом и без слежки.

![Окно Киры](docs/img/kira-ru.webp)

## Оглавление

1. [Что умеет Кира](#что-умеет-кира)
2. [Скачать](#скачать)
3. [Установка на Mac](#установка-на-mac) · [Mac не может проверить программу](#mac-не-может-проверить-программу)
4. [Установка на Windows](#установка-на-windows)
5. [Установка на Linux](#установка-на-linux)
6. [Первый запуск](#первый-запуск)
7. [Подключить модель](#подключить-модель)
8. [Что говорить](#что-говорить)
9. [Защита подключений: AI Connection Guard](#защита-подключений-ai-connection-guard)
10. [Что происходит с вашими данными](#что-происходит-с-вашими-данными)
11. [Обновление](#обновление)
12. [Если что-то не работает](#если-что-то-не-работает)
13. [Собрать самому](#собрать-самому)
14. [Лицензия](#лицензия)
15. [Поддержать проект](#поддержать-проект)

## Что умеет Кира

**Управлять компьютером.** Открывает и закрывает программы, сайты, папки и файлы. Нажимает кнопки, выбирает пункты меню, печатает и пользуется сочетаниями клавиш в том окне, которое перед вами. Меняет громкость, делает снимки экрана, ставит таймер. Быстрые команды работают без всякой модели.

**Управлять музыкой в любой программе.** «Выключи музыку» ставит на паузу то, что играет, какое бы окно ни было впереди. «Включи Yesterday в Spotify» находит именно эту песню и проверяет, что она заиграла.

**Менять настройки и рассказывать о компьютере.** «Выключи брандмауэр», «сколько места на диске?», «очисти корзину», «какие программы грузят процессор?». Управление компьютером вы разрешаете один раз. Перед рискованным Кира предупреждает и показывает саму команду, а права администратора система спрашивает у вас сама: ответить за вас Кира не может.

**Выполнять дела в несколько шагов.** «Открой браузер, найди погоду на завтра и скажи, брать ли зонт». Кира смотрит в окно, решает, что делать дальше, и говорит результат. Отправить сообщение, удалить или оплатить она может только после вашего подтверждения.

**Отвечать на вопросы** вслух или текстом на экране, по-русски и по-английски. Остановить её можно словом «стоп» в любой момент, даже пока она говорит.

**Защищать подключения к нейросетям.** Если вы пользуетесь облачными моделями через VPN или только из определённых стран, включите [AI Connection Guard](#защита-подключений-ai-connection-guard). Изначально защита выключена, а после включения она:

- останавливает запросы Киры, когда отключился VPN или страна либо сеть нарушают ваши правила, и снова пропускает их, когда всё в порядке;
- позволяет разрешить или запретить страны, отметить свои сети как доверенные и задать отдельные правила для каждого сервиса;
- может отвечать через модель на вашем компьютере, пока облако заблокировано;
- по аварийной остановке сразу прекращает все подключения к нейросетям: кнопкой, голосом или сочетанием клавиш;
- показывает, что было остановлено и почему, а личных данных в журнал не пишет.

**Возможности**, каждая включается отдельно:

| Возможность | Что делает |
|---|---|
| Защита подключений (AI Connection Guard) | Останавливает запросы к нейросетям, если отключился VPN либо страна или сеть не из разрешённых вами |
| Управление компьютером | Меняет настройки, управляет программами и службами, выполняет системные команды по вашей просьбе |
| Свои команды | Одна фраза открывает программы, папки и сайты и выполняет любые команды по порядку |
| Напоминания и будильники | На любой день и час, с повторением. Не пропадают после перезапуска |
| Память о вас | Помнит то, что вы попросили запомнить |
| Диктовка | Печатает сказанное туда, где стоит курсор, со знаками препинания |
| Выделенный текст | Перевести, сократить, исправить ошибки или вежливо ответить, в любой программе |
| Вопросы по вашим файлам | Находит ответ в документах Word, Excel, PowerPoint, PDF и тексте из выбранных папок |
| Зрение | Смотрит на снимок окна: «Что за ошибка на экране?» |
| Узнавать мой голос | Слушается только вас, а телевизор и других людей пропускает. «Стоп» работает для всех. Это удобство, а не замок: одно короткое слово похожим голосом может пройти |
| Отмена своих действий | Возвращает окна, громкость, напечатанный текст и файлы, изменённые по последней просьбе |
| Игровой режим | Освобождает видеопамять, пока вы играете |

**Запускать модели на вашем компьютере.** Кира смотрит на видеокарту и память, советует модель, которая будет отвечать быстро, скачивает её и запускает. Модели из Ollama и LM Studio тоже подходят.

**Говорить живым голосом.** 8 русских голосов и 8 английских: английский текст внутри русского ответа читает английский голос. Если она неверно ставит ударение, поправьте один раз, и она запомнит.

## Скачать

Всё лежит на странице [последнего выпуска](https://github.com/MrTylerRott/kira/releases/latest). Нужен один файл:

| Ваш компьютер | Файл |
|---|---|
| Mac с чипом Apple (M1 и новее) | `Kira_…_macos_apple-silicon.dmg` |
| Mac с процессором Intel | `Kira_…_macos_intel.dmg` |
| Windows 10 или 11, 64 бита (большинство компьютеров) | `Kira_…_windows_x64-setup.exe` |
| Windows 10, 32 бита | `Kira_…_windows_x86-setup.exe` |
| Windows 11 на ARM (Snapdragon) | `Kira_…_windows_arm64-setup.exe` |
| Ubuntu 22.04 и новее, Debian 12 и новее, 64 бита | `Kira_…_linux_x64.deb` |
| Другой Linux, 64 бита | `Kira_…_linux_x64.AppImage` |
| Linux на ARM64 | `Kira_…_linux_arm64.deb` или `.AppImage` |

Не знаете, какой у вас Mac? Меню Apple → **Об этом Mac**: там написано «Чип Apple M…» или «Процессор Intel». В Windows: **Параметры → Система → О системе → Тип системы**.

Нужны macOS 13 или новее, около 1 ГБ места на диске и интернет при первом запуске: распознавание речи и голос скачиваются один раз, около 0,6 ГБ.

Чем отличаются системы:

| | Модели, которые запускает сама Кира | Управление чужими окнами |
|---|---|---|
| Mac с чипом Apple | да | да |
| Mac с Intel | нет: модель через интернет, Ollama или LM Studio | да |
| Windows x64, ARM64 | да | да |
| Windows, 32 бита | нет: модель через интернет | да |
| Linux x64 | да | в сеансе X11; в Wayland только часть кнопок и полей ввода |
| Linux ARM64 | в Ubuntu 24.04, Debian 13 и новее | так же |

Сборки для 32-битного Linux нет: Ubuntu для таких компьютеров больше не выходит, и нужных Кире библиотек для них не делают.

## Установка на Mac

1. Откройте скачанный файл `.dmg`.
2. Перетащите значок Киры на папку **Программы** (Applications). Если там стоит прежняя версия, сначала закройте её и согласитесь заменить.
3. Откройте **Программы** и дважды щёлкните по **Кире**.
4. В первый раз Mac скажет, что не может проверить программу. Так и должно быть: перейдите к следующему разделу. Это делается один раз.

### Mac не может проверить программу

Сообщение звучит примерно так: «Apple не удалось подтвердить, что в „Kira“ нет вредоносного ПО». У Киры нет платной подписи Apple, поэтому Mac предлагает решить вам самим.

1. В этом сообщении нажмите **Готово** (на macOS 13 и 14 кнопка называется **Отменить** или **ОК**). **Не** нажимайте **Переместить в Корзину**.
2. Откройте меню Apple  → **Системные настройки**.
3. В списке слева выберите **Конфиденциальность и безопасность**.
4. Прокрутите вниз до заголовка **Безопасность**. Там будет написано, что запуск «Kira» заблокирован для защиты Mac. Рядом нажмите **Всё равно открыть**.
5. Подтвердите паролем или Touch ID.
6. Сообщение появится ещё раз. Нажмите **Всё равно открыть**.

Кира откроется, и дальше она запускается обычным двойным щелчком.

| Что вы видите | Что делать |
|---|---|
| Кнопки **Всё равно открыть** нет | Запустите Киру из «Программ» ещё раз и сразу вернитесь в настройки: кнопка видна примерно час после попытки |
| «Приложение повреждено, его не удаётся открыть» | Файл скачался не полностью. Удалите его и скачайте заново со страницы выпуска |
| Mac принадлежит компании или школе | Такой запуск мог запретить администратор. Обратитесь к нему |

Скачивайте Киру только из этого репозитория. На странице выпуска GitHub показывает рядом с каждым файлом контрольную сумму SHA-256: её можно сверить со своей.

Объяснение самой Apple: [Безопасное открытие приложений на компьютере Mac](https://support.apple.com/ru-ru/102445).

### Разрешения

Кира попросит три разрешения в своём окне. Нажмите **Разрешить** у каждого:

- **Микрофон**, чтобы слышать вас.
- **Универсальный доступ**, чтобы читать окна, нажимать кнопки и печатать. Включите Киру в открывшемся списке.
- **Запись экрана**, только для вопросов по картинке на экране. Включите и откройте Киру заново.

Если микрофон в настройках уже включён, а Кира всё равно просит, нажмите рядом **Спросить заново**.

## Установка на Windows

1. Запустите скачанный `setup.exe`. Права администратора не нужны.
2. Если появится синее окно «Система Windows защитила ваш компьютер», нажмите **Подробнее**, затем **Выполнить в любом случае**. У программы нет платной подписи Microsoft.
3. Нажимайте **Далее** до конца. Прежняя версия обновится, настройки сохранятся.

## Установка на Linux

**Ubuntu, Debian:** в папке со скачанным файлом выполните

```bash
sudo apt install ./Kira_*_linux_*.deb
```

**Другие системы:** разрешите запуск файла AppImage и запустите его:

```bash
chmod +x Kira_*_linux_*.AppImage
./Kira_*_linux_*.AppImage
```

Чтобы Кира управляла другими программами, выберите сеанс **X11 (Xorg)**. В Ubuntu 22.04 и 24.04 нажмите на своё имя на экране входа, затем на шестерёнку в углу и выберите **Ubuntu на Xorg**.

Wayland никому не даёт управлять чужими окнами, мышью и клавиатурой. Речь, ответы, запуск программ и сайтов там работают. Сочетания клавиш, перемещение окон, снимки экрана и остановка Киры по Esc или мыши не работают. Чтобы остановить её, скажите «стоп».

Поддержка Linux появилась в версии 1.7.0. Она проверена на Ubuntu 22.04 и 24.04 в сеансе X11 на проверочных машинах, но пока не на множестве настоящих компьютеров. Если что-то не так, [сообщите](https://github.com/MrTylerRott/kira/issues/new/choose).

## Первый запуск

1. Подождите, пока скачаются голос и распознавание речи. Ход виден в окне.
2. Скажите «Кира, открой калькулятор». Кружок на экране загорится, когда она вас услышит.
3. Быстрые команды уже работают. Для разговора и дел подключите модель.

## Подключить модель

Достаточно одной. Сменить её можно когда угодно.

| Если вы… | Сделайте так |
|---|---|
| уже платите за **ChatGPT** (Plus или Pro) | **Настройки → Модели по подписке → ChatGPT → Войти**. Войдите в браузере, вернитесь и нажмите **Использовать** |
| уже платите за **Claude** (Pro, Max или Ultra) | Там же: **Claude → Войти**. Программу Anthropic Claude Code, около 130 МБ, Кира скачает сама |
| хотите **бесплатно и без скачивания** | **Модели → Через интернет**: Groq или Google Gemini. Нужен только бесплатный ключ |
| не хотите, чтобы слова **уходили в интернет** | **Модели → Скачать**. Кира посоветует, что потянет ваш компьютер |
| пользуетесь **Ollama** или **LM Studio** | **Модели → Через интернет → Свой сервер** |

По ключу подключаются OpenAI, Claude, Gemini, OpenRouter, DeepSeek, xAI, Mistral, Groq и Z.ai. Пошаговая инструкция для каждого есть в программе, в разделе **Помощь**.

Проверьте: скажите «Кира, на какой модели ты работаешь?»

## Что говорить

Начинайте с имени; пока идёт разговор, его можно не повторять.

| Скажите | Что будет |
|---|---|
| «Открой Телеграм», «Закрой окно» | Программы и окна |
| «Поставь громкость 30», «Сделай на 10 процентов тише», «Следующий трек» | Звук и музыка |
| «Поставь таймер на десять минут» | Таймер |
| «Найди рецепт блинов» | Поиск в интернете |
| «Нажми Сохранить», «Прокрути вниз» | Окно, которое перед вами |
| «Напечатай: буду в шесть» | Печать |
| «Напомни завтра в девять позвонить маме» | Напоминание |
| «Подумай как следует: что взять в горы на неделю?» | Ответит модель посильнее |
| «Ударение в слове договор на последний слог» | Кира запомнит, как говорить это слово |
| «Стоп», «Отмена» | Сразу остановится |

## Защита подключений: AI Connection Guard

Встроенная защита подключений к нейросетям. Она следит за сетью и останавливает запросы Киры, когда нарушены ваши правила: отключился VPN, сменилась страна или сеть. Вместо облака может ответить модель на компьютере. Есть аварийная остановка, правила для каждого сервиса, доверенные сети и журнал без личных данных.

Защита управляет Кирой и программами, которые она запускает. Это не VPN и не системный брандмауэр. Подробно, на английском: [обзор](docs/ai-connection-guard/overview.md), [с чего начать](docs/ai-connection-guard/getting-started.md), [режимы](docs/ai-connection-guard/protection-modes.md), [чего она не может](docs/ai-connection-guard/known-limitations.md).

## Что происходит с вашими данными

- Речь распознаётся и звучит на вашем компьютере. Звук не записывается и никуда не уходит.
- Если модель работает на компьютере, просьбы остаются на нём.
- Если модель в интернете, её владелец получает ваши просьбы и, пока выполняет просьбу, текст и кнопки открытого окна, названия открытых программ, песен и видео, которые играют или стоят на паузе, громкость и вывод системных команд. При включённом **Зрении** — ещё и снимок окна. Кира предупредит об этом до включения.
- «Ты сделала не то» сохраняет вашу просьбу и действия Киры в файл на вашем компьютере. Сама она его никуда не отправляет; посмотреть, скопировать и удалить записи можно в разделе **Возможности**.
- Ключи и вход в ChatGPT хранятся в защищённом хранилище системы. Вход в Claude по подписке хранит сама программа Claude Code.
- Телеметрии, аналитики и рекламы нет. Сама Кира выходит в интернет за моделями и обновлениями, а если включена защита, то и для проверки сети.

## Обновление

Кира проверяет новую версию при запуске и четыре раза в сутки. Когда она выйдет, у пункта **Обновление** в окне появится красная **1**. Нажмите **Обновить**: Кира скачает файл, проверит подпись и откроется заново. Настройки, память и модели сохранятся. Без вашего нажатия ничего не ставится.

В Linux для обновления пакета `.deb` система спросит ваш пароль. Если кнопка не сработала, скачайте новый файл со страницы выпуска и установите так же.

## Если что-то не работает

- **Кира меня не слышит.** Настройки → Голос → Микрофон: полоска должна двигаться, когда вы говорите. Если стоит на месте, выберите другой микрофон.
- **Слышит, но ничего не делает.** Настройки → Проверка → **Проверить**: будет видно, в чём дело. На Mac посмотрите разрешение «Универсальный доступ».
- **Долго отвечает.** Возьмите модель поменьше или модель через интернет.

Не помогло? Нажмите **Сообщить о баге** внизу слева. Кира откроет заполненную страницу на GitHub: проверьте текст и отправьте его сами. Нужен бесплатный аккаунт GitHub. Об уязвимостях: [SECURITY.md](SECURITY.md).

## Собрать самому

Нужны Rust, [зависимости Tauri 2](https://v2.tauri.app/start/prerequisites/) и Tauri CLI. Библиотеки речи скачиваются вместе с пакетом `sherpa-onnx`, их нужно положить рядом с программой; точные шаги для каждой системы есть в [`.github/workflows`](.github/workflows). Команды и описание папок смотрите в [английском разделе](#build-from-source).

## Лицензия

[GPL-3.0 или новее](LICENSE). Киру можно использовать, изучать, менять и раздавать. Кто раздаёт изменённую версию, обязан открыть её код под той же лицензией, поэтому сделать из неё закрытый продукт нельзя. На название Kira и логотип лицензия не распространяется: изменённой версии нужны свои. Подробно: [COPYRIGHT.md](COPYRIGHT.md). Чужие компоненты: [THIRD_PARTY.md](rust/THIRD_PARTY.md).

## Поддержать проект

Кира бесплатная. Если она вам полезна, вы можете помочь её развитию. Переводите только в указанной сети: перевод в другой сети потеряется.

| Валюта | Сеть | Адрес |
|---|---|---|
| USDT | Tron (TRC20) | `TWTWcsfBA832pvJd1onKD3xeA4f1Ff2DNK` |
| USDT, USDC, ETH | Ethereum (ERC20) | `0x9e39F1aaBFf8Eb654eea6424959CE16e0495215D` |
| USDT, BNB | BNB Chain (BEP20) | `0x9e39F1aaBFf8Eb654eea6424959CE16e0495215D` |
| Bitcoin | Bitcoin | `bc1py6mx9fzz6ey92m0ywzrd5qxqrnkldg8gxfdn73hwcm4uwd8rsrzq8esgha` |
