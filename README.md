# <img src="docs/icon.png" width="36" alt=""> Tephra

**The coding harness for [Basalt](https://github.com/jesdga95/basalt).**

Code with a model on your own GPU, talk to it, let it use your PC, and run all of it from your phone. Tephra is a small, fast window for 64-bit Windows 10 and 11.

![The start screen](docs/start.png)

## Why

A local model has to read a whole session before it answers. If a harness changes something early in it, Basalt has to
read everything after that again, and a long session can take minutes. Tephra is built around that.

- **It keeps Basalt's cache.** Compaction starts exactly like the session did, so Basalt reuses what it has already read, and marks earlier messages as already acted on so the model does not repeat finished orders. With `"max-running": 2` in Basalt's config, which takes a little more graphics memory, the summary is written beside the work, so a long session does not stop for it.
- **It shows what is happening.** Writing speed, cache, context and prefill are always at the bottom left, and prefill
  counts up while a prompt is read.
- **It runs on your phone too.** The same Tephra, in your phone's browser, over your home Wi-Fi. It is encrypted, and there
  is nothing to install.
- **It leaves the model alone.** Tephra tells it what it cannot know, about a hundred words, and not how to work.
- **It can check its own work.** Turn on Checker in Settings, and a second session looks over finished work and sends it
  back if something is missing.
- **It updates with care.** A new Codex is tried on your own model first. Tephra switches only if it passes.
- **It listens.** Press Ctrl+M or Ctrl+D and talk. Speech becomes text on your PC, on the processor, so the GPU stays with Basalt.
- **It works hands-free.** Press Ctrl+H and just talk: each message is sent when you pause.
- **It can have a mouse of its own.** Turn it on in Settings, and the model works in one window while you go on using your PC, or shares the window in front with you if you turn that on too.
  You keep your mouse, your keyboard and the window in front, its window can be behind others or minimized, and your own input always wins.
- **It works on the monitor you name.** Say "use my second monitor", or the left, right, upright or main one. Its edge glows for a moment,
  and what the model opens goes there, in this chat or, if you say so, in every chat. Your other windows stay where they are.
- **It has full computer use**, thanks to [NVIDIA NOCA](https://github.com/NVIDIA/NOCA). Press Ctrl+U, and the model sees your
  screen and uses the mouse and keyboard.

## Where the design comes from

Tephra brings the best parts of three coding harnesses to Basalt. They were picked with
[FrontierHarness Eval v1.1](https://runta.com/blog/introducing-frontierharness-eval-v1-1/), which ran 22 harness setups with
five open-weight models.

| Harness | Its result over all five models | What it brought to Tephra |
| --- | --- | --- |
| [Codex CLI](https://github.com/openai/codex) | Lowest cost per solved task, $0.937 | **Its engine:** the whole of it, unchanged |
| [ZCode](https://github.com/zai-org/ZCode) | Highest pass rate, 61.9% | **Its accuracy:** a separate check of finished work, every request held against the real files, and what is missing sent back to be fixed |
| [OpenCode](https://github.com/anomalyco/opencode) | [Fastest](https://frontierharness.org/), 43m 43s per solved task (v2) | **Its speed:** streamed text drawn in batches, long chats loaded in pieces, and its light interface kit |

The eval tested those three, not Tephra. Tephra's own part is what sits between them and Basalt: keeping its cache, live
numbers, computer use, voice and the phone.

## Download

Get the installer from the [latest release](https://github.com/summonlabs/tephra/releases/latest). It is not signed, so
Windows names an unknown publisher.

1. Start Basalt with a model. Tephra looks for it at `http://127.0.0.1:8080`; Settings has a box for another address.
2. Open Tephra. It uses the Codex you already have, or fetches one if you have none.
3. Pick a folder, or none, and say what you want.

There is no model picker. Tephra uses whatever Basalt has loaded. Without Basalt you can still open and read your chats.

## Use it from your phone

<img src="docs/phone.png" width="560" alt="Linking a phone with a six-digit number, and Tephra's start page on it">

1. In Settings, turn on **Use in the browser**, then **Use on your phone**. Tephra lets phones through Windows Firewall itself; Windows may
   ask you once.
2. Open the address it shows on your phone, on the same Wi-Fi.
3. Type the six digits from the phone into Tephra on the PC. They are random, work once and last two minutes.

> [!WARNING]
> **Use this only on a network you trust: your own at home, or a secure workplace network where only trusted people get access.
> Never in a hotel, airport or coffee shop.** Windows must have the network set to Private, or phones cannot connect.
>
> Anyone on the same network can open the address, but they only see a number to link with. They get in only if you type that number
> into Tephra on the PC, so never type one you did not ask for.
>
> **What goes between the phone and the PC is encrypted:** your chats, your orders, the six digits and the device's key. Both sides
> agree on new keys each time the page connects, and the keys are never sent. The address still starts with http, and a browser may
> call it "not secure", as https on a local network would need a certificate installed on every phone. The encryption keeps out
> anyone who listens in. It cannot help if someone who controls the network changes the page itself on its way to the phone.
>
> **A linked device can do what you can do in Tephra.** It can send messages, switch to Full and turn on Use this PC, which lets the
> model use your mouse, keyboard and any app. Link only your own devices, remove the ones you no longer use, and turn off
> **Use on your phone** when you do not need it.

Everything between the phone and the PC is encrypted, without a certificate to install. It is the same interface as on the PC and
stays in step with it: chats, live answers, Stop, permissions, Use this PC, settings.
Basalt's numbers stand under the message box: writing speed, cache, context and prefill, which counts up while a prompt is read.
Both switches are off until you turn them on. Phones give their microphone only to https pages, so on the phone use the mic of
its keyboard.

Turn on **Close to tray** in Settings, and closing the window leaves Tephra running beside the clock. Work goes on and the phone
stays connected. Click its icon, or start Tephra again, to bring the window back; right-click the icon to quit.

With Use in the browser on, Tephra also opens in a browser on the PC, at `http://127.0.0.1:7777`. A script can send it a message there:

```powershell
Invoke-RestMethod http://127.0.0.1:7777/do -Method Post -Headers @{ 'X-Tephra' = '1' } -Body '{"do":"send","text":"Run the tests"}'
```

## Give it files

Drop files or folders on the window, paste them, or click the paper clip, also on the phone. Each shows above the message box with its name and size until you send it, with or without words. Tephra copies them into `attachments` in the folder of the chat and tells the model where they are. It works on the copies, and your own files are never touched. Pictures go to the model as pictures. A message takes 20 files or folders of up to 20 GB each, or 500 MB each from a browser or phone.

## Have it done at a time

Say or write "every morning at 8, sort my downloads", and Tephra does it from then on. **Settings → Scheduled tasks** lists every task with
its next and last run and how that went. There you can switch each one off, change it, run it at once or delete it. Nothing is scheduled
until you ask for it.

- **Each run is a chat** that you can read and go on with. Tasks run one after another, and wait while another chat is at work.
- **Nobody is watching, so it does less.** A task changes files only in its folder. Whatever sends, buys, pays or deletes is not done:
  it waits in the chat until you say yes. Any program or script that Tephra does not know to be harmless waits too. An existing file can be
  written anew.
- **It keeps out of your way.** A task waits while you are in a game or a full-screen program, and one that needs the screen waits until your
  mouse and keyboard have rested for two minutes.
- **Tephra has to run,** in its window or in the tray, and so does Basalt. The PC is not woken. A missed run is made up for once, up to a day
  late, or skipped if you want that.

## See where the context goes

Click the numbers at the bottom left. The panel shows what fills the session, what each request cost, how much was
reused, and totals over all sessions.

<img src="docs/context.png" width="510" alt="The Context panel">

## See what it did

Beside the chat, **What Tephra did** tells in plain words what was done for your last request, what it is doing now, and how long it took. A step that failed or was not allowed is shown as not done. **Undo everything** puts the files back as they were, for the whole job if it took several requests. The button at the top right shows and hides it.

<img src="docs/did.png" width="820" alt="A chat with the panel What Tephra did beside it">

## Say what can wait

Say "when you have some time, can you ..." in the middle of a job, and it is not forgotten. Once the work is done, it stands below the chat with **Do it now** and **Forget it**, also after a restart. Nothing starts by itself.

## See every change

Each request lists the files it changed. Pages that you are building open in a preview beside the chat.

<img src="docs/changes.png" width="510" alt="A new file in the Changes panel">

## Watch it over a game

Turn on **On-screen numbers** in Settings, and Basalt's numbers stand on the left or right of the screen, at the top, in the middle or at the
bottom, over games and other programs.
Drag them into the order you want, choose which ones show—including GPU memory, prefill time and drafts taken—pick percentage precision (`99%`, `99.9%` or `99.95%`), and set how many stand side by side. The status clock resets for each phase (`Prefilling`, `Thinking`, or a tool step), so a slow step stands out at once.

Turn on **Chat on the screen** there too, and the chat stands next to them on a see-through ground: above, below, left or right of the numbers. It shows what you say, what the model thinks and what it answers. Hands-free, your words appear while you speak. Width, height, text size and background have sliders, and the screen follows as you move them.

Clicks go through both. The model does not see them, and screenshots and recordings leave them out. For a demo, turn on **Show in
recordings**; the model then sees them too.

## Go back, copy, fork

Every message, answer and command output has a copy button. Edit an earlier message to go on from there; the files on disk
stay as they are. Delete a message, and it goes with everything after it. Fork any answer into a chat of its own. Ctrl+F finds text in the chat, and Up in an empty message box
brings back what you asked before.

**Undo what it did to your files.** Before the model changes a file, by a command, an edit or in a window such as Word, Excel or Notepad, Tephra keeps a copy. Say "undo that" or press **Undo changes** under the request, and the files are as they were. If you changed one of them since, Tephra asks first. If a program still has it open, Tephra says so, as that would write its own version over it; Word, Excel and PowerPoint close it and open it again by themselves when all is saved. What was sent, bought or deleted elsewhere cannot be undone, and Tephra says that too. The copies stay on your PC for 14 days and take 500 MB at most. You can see, delete and switch them off under **Settings > Undo for its work**.

Pin the chats you come back to, and archive the ones you are done with. They fold away at the end of the list.

## Talk instead of typing

Press Ctrl+M or Ctrl+D, or the mic, to start, and again to stop. The words appear as you speak, and nothing is sent until you send
it. Esc throws them away.

Press Ctrl+H, or the button beside the mic, to talk hands-free: the mic stays on and each message is sent when you pause, a little later if you stop in the middle of a sentence. While you talk, the model clicks and presses nothing. Press Ctrl+H again, or End, to stop. Esc twice stops the model at its work, whatever program you are in.

To start without a key, turn on **Settings → Voice → Start by voice** and say "Tephra" or "Okay Tephra" at the start of a sentence: "Tephra, open my mail." Hands-free starts and takes the rest of the sentence as your message. After a minute in which nobody speaks and nothing is being done, it goes back to waiting for its name. This is off at first and needs a speech model of 35 MB, once. While it is on, the microphone is on, and a line beside the message box says so. The start of what is said is read on the processor, and nothing of it is kept or sent. While another program uses the microphone, such as in a call, Tephra closes it and waits.

Talk while the model works, too. Your words reach it together with a fresh picture of its window, and an action it had planned before it heard you is not carried out. A series of clicks or a key it holds stops at your first words, and the model learns how far it came.

For a job of several points the model keeps a list in the chat and ticks off what is done. The list stays through your messages, a summary of the chat, a crash and a restart. If a job breaks off, press Continue: the model first looks how things stand, so that nothing is done twice. After a restart of Tephra it always waits for you. If only Basalt or Codex broke off, it can go on by itself after half a minute, if you turn that on in Settings.

You can also talk to Tephra itself: "start a new chat", "open my budget chat", "call this one Trading", "pin this chat", "archive the budget chat", "put the numbers in the middle right". The model starts, opens, names, pins and archives chats, brings them back, and changes a few settings: chat detail, thinking, the on-screen numbers and chat, the speech model, when a chat is summed up, and the context length, which Basalt takes at its next start. Each change shows above the message box with **Undo**. Full access, administrator rights, sharing your mouse, linking phones and deleting chats stay in your hands.

By default Tephra downloads [Cohere Transcribe 2](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) as `Q5_K_M` (1.66 GB, the best overall pick) once, with [Cohere Transcribe 2 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) (528 MB, fastest) or the full `Q8_0` (2.35 GB), or any local [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) `.gguf` or `whisper.cpp` `.bin` model selectable right when you first click the mic or under **Settings → Voice**. It writes 14 languages (using the one Windows is set to), stays warm while you talk, and unloads when you stop so the GPU stays free for Basalt.

Names the speech model does not know, such as those of your windows and of what the chat is about, are put right by their sound.

With **Settings → Voice → Talk back**, Tephra reads its answers aloud while you talk hands-free, without the steps in between. It falls silent as soon as you talk over it. Speak a little louder than it does. It is off at first. **Get them** fetches five natural English voices once (66 MB): Imogen, Easton, Zoey, Toby and Edwin. They were chosen from 25 by measuring pitch, pace and sound, and then by ear. **Voice** opens the whole list: these five, and behind **More voices** 20 more and those of Windows. **Listen** lets one speak, and pressing its name uses it; one that is not on your PC yet is fetched by that (0.3 MB). They are made by [Phonon](https://huggingface.co/gradium/phonon-31m-en) on the processor of your PC, and nothing is sent anywhere. They have a volume of their own, and while Tephra talks, "turn it up a bit" means that voice, and **Add a file** takes any other [voice made for Phonon](https://huggingface.co/gradium/phonon-voices). Without them, Tephra uses a voice Windows already has.

Say "turn up the PC", "set the volume to 30 percent", "mute" or "pause the music", and it is done in one step.

Tephra listens to the microphone that is the default input in Windows. Nano is the fastest speech model; Q5 makes fewer mistakes with names and technical words.

## Two mice, one PC

The model uses your mouse at first. Turn on **A mouse of its own** under **Settings > Use this PC**, and it can work in one window with that, while you do something else with yours. Tell it to play a game or use an
app, and it takes that window and leaves the rest of your PC to you. It never moves your
mouse unless you turn on **Share my mouse**. The taskbar, the Start menu and the desktop stay yours. There is no
virtual machine.

- **Its window can be anywhere:** in front, on another monitor, behind your windows, or minimized. In front, it keeps its own mouse until you move yours inside that window. Minimize it, and it keeps running. Click it
  in the taskbar, and it is back.
- **It has its own cursor,** in your color, with an outline and a name. It shows only where the model's window can be seen, and not in
  games unless you want it. All of it can be turned off, and the model works just the same.
- **It opens programs and places their windows,** for example small at the top of your second monitor, without the taskbar.
- **It can ask what something is.** When it points at a button, an icon or a chart, many programs tell it the name, the description,
  the value, and whether it is switched off. It uses the interface made for screen readers. Games show their descriptions in the picture.
- **It fills in text fields,** can replace what is in them, and is told whether the text arrived.
- **You can move and resize its window** while it works. The model always gets it in a picture of the same size.
- **Share the window in front.** Off unless you want it, for playing or working in the same window together. Turn on **Share my mouse** under **Settings > Use this PC**. When the model's window is then in front and your hand is off the mouse for half a second, clicks, drags, hovers and scrolls go straight to the window natively—so games and apps that read the real cursor respond smoothly. Tephra puts your cursor back only if you have not moved it, ignores its own clicks, and switches right back to silent background messages the moment the window goes behind others, is covered, or you move the mouse.
- **Your mouse and the game do not fight.** While the model plays a game that is in front, moving your mouse over it does nothing. One click in the game goes through and gives it back to you.
- **It sees what happens in between.** With a model that watches video, such as Muse Glimmer 1.5 in Basalt, a message that flashes up during an action is shown to it as a short clip.
- **You see when it works.** The monitor it works on has a glowing edge for as long as it does. You can switch that off.
- **It knows the buttons by name.** Most programs tell Windows what they hold: every button, color, menu and field. The model reads that at once and uses them by name, also in a window behind others, without your mouse. Games and canvases do not tell, there it looks and clicks.
- **It shows you.** Ask where something is, and it draws a ring around it on your screen.
- **A click lands on what it is for.** The picture only tells roughly where something is. The exact place comes from Windows: by the name of the thing, by its row ("Download for Daily Installs"), by its column, or by its neighbour ("the field below Email"). If two things fit equally well, nothing is clicked and the model has to say which. In games and canvases it goes by the picture.
- **Go back to earlier work.** Say "go back to the budget", also days later and in another chat. Tephra remembers which window it was, what you asked for and where it stopped. Deleting a chat removes that as well.
- **Send and Delete wait.** A click or key that cannot be taken back is marked on the screen and waits 2.5 seconds. Say stop or press Esc. You can switch that off.
- **Shortcuts, too.** In its own window the model presses keys together, such as Ctrl+R or Alt+Left, without touching your keyboard.
- **It brings windows to you.** Ask it to open a game, bring it to the front or let it fill the screen. It is not bound to one window, and leaves it when you mean the rest of the PC.
- **Your own input wins.** If you click or type inside the model's window yourself, Tephra pauses until you finish (1.2 s idle) or switch away, then shows the model a fresh picture before it acts again. A brief mouse nudge that changes nothing lets the model go straight on without wasting a turn.
- **Tephra learns how each program takes clicks** and remembers it. Games built on SDL, for example, need them sent in another way.
- **It notices when the model gets nowhere.** Disabled or greyed-out buttons are caught on the first click, through accessibility or by sight. Dead retries, toggle loops and repeating cycles are caught even over animated backgrounds, with a close-up showing where the click landed, and refused if the model keeps repeating them. If it keeps opening a place where nothing it does has any effect, such as a page that is only for viewing, Tephra says so and then stops opening it.

Tried with Firefox, Balatro and STONKS-9800. Programs differ, so this is what to expect:

- Some take only the real mouse, such as Paint in Windows 11. With **Share my mouse** on, Tephra borrows yours there for a moment at each action and gives it back.
- Keys pressed together, such as Ctrl+S, do not work in a window behind others. The model uses menus and buttons there.
- A program that runs as administrator, as games do when Steam does, needs Run as administrator in Tephra too.

You find the switches under **Use this PC** in Settings.

## Show it once

Turn on **Learn tasks by watching me** under **Settings > Tasks you show Tephra**. Say "watch me do this", do the task with your own mouse and keyboard, and say "done". From then on, "do the weekly report" is enough. It also works in a window of another size and with other values.

- **It is a text you can read.** Tephra writes down which program, which button by its name, and what went into which field. Open, change, rename or delete it in Settings, or ask the model to.
- **It is a guide, and nothing is played back.** The model does each step itself and looks at the result. If a step no longer fits, it looks for the same thing elsewhere or asks you.
- **You see when it watches.** A mark stands at the top of every screen. Without the mark it does not watch. It ends when you say done hands-free or type it, press **Done** or **Throw away**, after 5 minutes without anything new, and after 30 minutes.
- **Passwords stay yours.** Tephra does not follow your letters at all. It reads a field after you filled it in, and only if Windows says that it is an ordinary one. Password fields, payment card numbers, fields without a name, password managers and private browser windows are left out, and the model asks you there. Opera, Vivaldi and other browsers that do not tell are left out altogether.
- **It stays on this PC,** in the folder `learned`. If the model on your PC does the task, it reads that text like any message.

What has no name, as in games, is kept as a small picture of the spot. A program that runs as administrator can only be watched if Tephra does too.

## Full computer use

Press Ctrl+U, or **Use this PC** under the message box, and the model can see your screen, click, drag, scroll and type. It
works through the Windows controller of [NVIDIA NOCA](https://github.com/NVIDIA/NOCA), which Tephra downloads once (79 MB),
and needs a model that can see images. It can do several actions in one go without waiting between normal steps, stops to look when something gets in the way, and
knows a remembered button again when the window has another size. It brings the window it means to the front by itself.

After every action the model gets one new picture of the screen, even if its script forgets to ask for it. Old pictures are
left out of what the model reads, so they do not fill the session. Keys sent without naming a window go to the one the model
last used, only while that window is still in front. Otherwise nothing is typed.

**Homemade screen scripts are banned, and Tephra enforces it.** Before every command, Tephra checks the command and the
script it starts. If it clicks, types, takes a picture of the screen or reads text from pictures (OCR) by itself, Tephra
refuses it and ends the model's turn. Such scripts meander: the model writes one, it breaks, it writes another, and minutes
go by without the job getting done. NVIDIA's controller already does the job.

It is off until you turn it on. The switch works at once, also while the model is working. In Auto, the default, and in Full, Tephra does not ask before clicks and key presses, and
the model can then use any app. Choose Ask first, and it asks before each one. For apps that run as administrator, turn on Run as administrator in Settings; the commands
the model runs then get those rights too.

The pictures show the real window with made-up chats. Tephra is tested with
[Muse Glimmer 1.5 30B](https://huggingface.co/SummonGovernance/Muse-Glimmer-1.5-30B-abliterated-short-thinking-Basalt)
on an RTX 5090.

## Good to know

| | |
| --- | --- |
| Shortcuts | Ctrl+D dictate, Ctrl+H hands-free, Ctrl+U use this PC, Ctrl+B hide or show the sidebar, Ctrl+E File Explorer, Ctrl+F find, Alt+Up and Alt+Down jump between messages, Up earlier messages, Ctrl+N new chat, Ctrl+, settings |
| Commands | Type `/` in an empty message box: `/compact`, `/new`, `/pc`, `/watch`, `/numbers`, `/effort`, `/mode`, `/fork`, `/rename`, `/context`, `/export`. Tephra does them itself, so they never reach the model |
| Projects | A project is a real folder. Drag it by its name to order the list, or click the pencil to rename it, here and on the PC. If you rename it in Windows, its chats ask before they use the new name |
| Permissions | Auto (works in the folder without asking, the default), Ask first or Full |
| While it works | Enter tells it now, Tab sends a message when it is done, Esc stops it |
| Chat view | From answers only to every step, in Settings |
| At launch | The start page, or the last chat, in Settings |
| Compaction | Set it by percentage or by tokens. With `"max-running": 2` or more in Basalt it happens beside the work |
| Context length | Settings lists every model with its own; Basalt uses it when that model starts |
| Export | Saves a session as readable text or as Codex's full log |
| No folder | New files go in their own folder under `Documents\Tephra` |

Your own Codex and its settings are never changed.

## Where Tephra keeps things

This is every folder Tephra makes, whether you installed it or built it yourself. Paste a path into File Explorer to open it.

**Chats and the Codex engine's data:** `%APPDATA%\com.summonlabs.tephra`

```text
com.summonlabs.tephra\
├─ codex\                    Codex's home folder, apart from your own ~\.codex
│  ├─ sessions\YYYY\MM\DD\   one .jsonl log per chat, with its screenshots inside
│  ├─ archived_sessions\     chats you went back in, as they were before
│  ├─ *.sqlite               Codex's databases: chat list, history, queue, logs
│  ├─ config.toml            written by Tephra at each start, so changes you make there are lost
│  ├─ catalog.json           the model Basalt has loaded, also written at each start
│  ├─ skills\                skills that come with Codex
│  └─ .sandbox\, .sandbox-bin\, .tmp\, tmp\, thread-writer-locks\    Codex's working files
├─ codex-trial\              only while a new Codex is being tried
├─ engine.log, trial.log     messages from Codex's last start
├─ tephra.png                the icon on notifications
└─ admin                     there only if Run as administrator is on
```

**Settings and downloads:** `%LOCALAPPDATA%\com.summonlabs.tephra`

```text
com.summonlabs.tephra\
├─ EBWebView\                the window's browser data, with your Tephra settings
├─ engines\<version>\        Codex versions that Tephra downloaded
├─ jobs\                     lists of jobs that are not finished yet, one file per chat
├─ learned\                  tasks you have shown, one text file each, with pictures of what has no name
├─ attached\                files you put into a message, until you send it; emptied at each start
├─ undo\                     copies of files from before the model changed them, and what it changed
├─ voice\                    downloaded voice models and choice.json, after you first turn on the mic
└─ computer\                 after you first turn on Use this PC
   ├─ on, spoke              whether it is on, and a note that you sent a message
   ├─ buttons.json           buttons the model was told to remember
   ├─ ways.json              how each program takes the model's clicks
   ├─ pointer.json           how the model's cursor looks
   ├─ hidden.json            only while its window is minimized: how to put it back
   └─ v0.0.2\                NVIDIA's controller and its logs
      ├─ run-<number>\       keys for one run
      └─ answer-<number>.json    the last picture of the screen, replaced at each action
```

**Elsewhere**

| | |
| --- | --- |
| `Documents\Tephra\<date-time>` | Files from chats that have no project folder |
| `%TEMP%\tephra-trial` | A small test project, only while a new Codex is being tried |
| `%LOCALAPPDATA%\Tephra` | The program, if you used the installer. You can pick another folder there |
| Windows registry, `HKEY_CURRENT_USER` | The name and icon for notifications, and the installer's entry in Windows' list of apps |
| Windows Firewall | One rule, `Tephra phone page`, if you turn on Use on your phone |
| Basalt's config | Changed only if you set Context length in Tephra |

The `codex` folder follows Codex's own layout, so a new Codex may add files or rename them. Screenshots are stored inside the
chat logs, so a long chat that uses the PC can reach hundreds of megabytes.

Updating keeps all of this. The uninstaller has a box to delete the app data, which removes both `com.summonlabs.tephra`
folders with your chats. `Documents\Tephra` always stays.

A copy you build yourself uses the same folders as an installed one, so both show the same chats. To keep yours apart, change
`identifier` in `src-tauri/tauri.conf.json` and the same name in `src-tauri/src/admin.rs` and `src-tauri/installer/hooks.nsh`.

## Building

You need [Rust](https://rustup.rs) 1.93 or later, Node.js 22 or later, CMake, and the C++ build tools and Windows SDK from
Visual Studio.

```powershell
npm install
./build-release.ps1
```

The installer ends up in `src-tauri/target/release/bundle/nsis`. `npm run tauri dev` starts a copy that changes as you edit.

Building also makes `node_modules`, `dist` and `src-tauri/gen` in the source folder, and `src-tauri/target`, which can grow to
tens of gigabytes. Git ignores them, and you can delete them at any time. The voice library also makes short links to its build folder in
`%LOCALAPPDATA%\tcs`.

`cargo test` in `src-tauri` runs the tests. They need no model.

## Built on

- The open-source [Codex](https://github.com/openai/codex) engine, which runs as a separate program
- [OpenCode](https://github.com/anomalyco/opencode)'s ways to stay fast, and its interface kit
- [ZCode](https://github.com/zai-org/ZCode)'s separate check of finished work
- The design of [dsh-context](https://github.com/bowenliang123/dsh-context) for the Context panel; the code is Tephra's own
- The Windows controller of [NVIDIA NOCA](https://github.com/NVIDIA/NOCA) for using the PC, which runs as a separate program
- [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) for speech
- [Phonon](https://github.com/gradium-ai/xn-ptts) by Gradium for the voices of Talk back
- The [noble](https://github.com/paulmillr/noble-ciphers), [dalek](https://github.com/dalek-cryptography/curve25519-dalek) and [RustCrypto](https://github.com/RustCrypto/AEADs) libraries for the encryption: X25519 and ChaCha20-Poly1305
- Anthrosevka Mono by Nan Xiao, for code

The volcano is the Fissure 8 cone at Kīlauea on 28 June 2018, photographed by the United States Geological Survey.

## License

[MIT](LICENSE). The work of others is listed in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Tephra is a separate project, not made or endorsed by Basalt, OpenAI, OpenCode, Z.ai, Cohere, Gradium or NVIDIA.
