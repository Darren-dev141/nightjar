# JSON for other programs

[Nightjar docs](index.md) › [Launcher integrations](FRONTENDS.md)

`nightjar json <request>` lets a launcher, a plugin or a script use the PCs, games and settings Nightjar already has. It opens no window. It needs Nightjar 8.0.2 or later for Windows, Linux or macOS.

| Request | Answers with |
| --- | --- |
| `hosts` | `hosts`: the saved PCs and what they do now |
| `games <PC> [--covers]` | `games`: the PC's games. `--covers` first loads the covers this device doesn't have yet |
| `wake <PC>` | nothing more; the PC needs a moment to start |
| `state [--watch]` | what Nightjar streams. `--watch` writes a line a second until you stop reading |
| `disconnect` | nothing more; leaves the stream, or stops one that is starting |
| `quit [<PC>]` | nothing more; quits the streamed game, or the game that PC runs |
| `settings [changes]` | `settings`, after the changes |

`<PC>` is the PC's `id`, or its name in any case. To **start** a game, use [`nightjar stream <PC> <game>`](FRONTENDS.md#windows-and-linux) with the game's `uuid`, or its `name` when that is empty.

In the Flatpak, write `flatpak run io.github.ramazankara.nightjar json hosts`.

## Every answer

One JSON object on one line of standard output. Messages for people go to standard error.

```json
{"interface":1,"nightjar":"8.0.2","ok":false,"error":{"code":"no_such_host","message":"no saved PC is named attic or has that UUID"}}
```

- The exit code is 0 when `ok` is true, 1 when it is false, and 64 for a command line Nightjar doesn't know. Versions before 8.0.2 answer every `json` request with 64.
- New fields can appear in any version, so ignore those you don't know. `interface` grows only when an existing field changes its meaning or goes away.

| `error.code` | Meaning |
| --- | --- |
| `no_such_host` | No paired PC has that id or name, or several have the name |
| `unpaired` | The PC no longer knows this device |
| `no_identity` | This device has never paired a PC |
| `away` | The PC doesn't answer |
| `cannot_wake` | Nightjar knows no network card to wake the PC by |
| `not_running` | The PC runs no game |
| `other_device` | The PC's game belongs to another device |
| `no_stream` | There is no stream to leave |
| `locked` | Nightjar's app lock is on. Only `state` and `disconnect` work then |
| `busy` | A Nightjar window is open and didn't answer; try again |
| `no_config`, `failed` | Something else; `message` says what |

## `hosts`

```json
{"id":"0F1E…","name":"Living room PC","state":"playing","can_wake":true,"running":{"id":7,"uuid":"A1B2…","name":"Amber Harbor"}}
```

`state` is `on`, `playing` (a game runs), `away` (asleep, off or not reachable: a network can't tell these apart) or `unpaired`. `running.name` is null for a game Nightjar has not seen in the PC's list. The answer takes up to four seconds when a PC is away.

## `games`

```json
{"ok":true,"host":"0F1E…","live":true,"games":[{"id":7,"uuid":"A1B2…","name":"Amber Harbor","running":true,"favourite":false,"hidden":false,"last_played":1766361600,"cover":"/home/deck/…/7-v2.img"}]}
```

- `live` is false when the PC is away and the list is the last one it sent.
- `favourite`, `hidden` and `last_played` (seconds since 1970, or null) are this device's own.
- `cover` is a PNG or JPEG file, whatever its name ends with, or null. Read it, don't change it.

## `state`

```json
{"ok":true,"open":true,"starting":false,"stream":{"host":"0F1E…","host_name":"Living room PC","game":"A1B2…","game_name":"Amber Harbor","width":1280,"height":800,"fps":90,"hdr":true,"codec":"HEVC","bitrate_kbps":30000,"seconds":640,"live":{"shown_fps":89.97,"received_fps":90.0,"mbps":27.41,"network_ms":3.1,"host_ms":4.2,"decode_ms":2.2,"loss_percent":0.0}}}
```

`open` says whether a Nightjar window is open, and `stream` is null when none streams. `live` holds the last second's measurements, null where there is none. `network_ms` is the round trip to the PC.

## `settings`

```json
{"ok":true,"settings":{"width":0,"height":0,"fps":90,"bitrate_kbps":0,"hdr":true}}
```

These are the main settings on Nightjar's settings page, used from the next stream on. A PC or game with settings of its own keeps them. 0 means this screen's size or rate, or an automatic bitrate.

| Change | Values |
| --- | --- |
| `--resolution` | `1280x800` and so on, or `native` |
| `--fps` | 10 to 500, or `display` |
| `--bitrate` | 500 to 2000000 Kbps, or `auto` |
| `--hdr`, `--no-hdr` | |

To change something for one stream only, give [`stream` its options](FRONTENDS.md#windows-and-linux) instead.
