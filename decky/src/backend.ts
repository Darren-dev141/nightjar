/** Typed calls of the backend's methods (`main.py`). */

import { callable } from "@decky/api";
import type {
  Answer,
  Game,
  Host,
  NightjarCopy,
  NightjarState,
  ShortcutSpec,
  StreamSettings,
} from "./types";

type Copy = Answer<{ copy: NightjarCopy | null }>;
type Changed = Answer<{ copy: NightjarCopy | null; newer: string | null }>;
type Done = Answer<object>;

export const getNightjar = callable<[], Copy>("get_nightjar");
export const checkUpdate = callable<[], Changed>("check_update");
export const updateNightjar = callable<[], Changed>("update_nightjar");
export const installNightjar = callable<[kind: "flatpak" | "appimage"], Changed>("install_nightjar");

export const getHosts = callable<[], Answer<{ hosts: Host[] }>>("get_hosts");
export const wakeHost = callable<[host: string], Done>("wake_host");
export const getGames = callable<
  [host: string, covers: boolean],
  Answer<{ host: string; live: boolean; games: Game[] }>
>("get_games");
export const getCover = callable<[path: string], Answer<{ url: string | null }>>("get_cover");

export const STATE_EVENT = "nightjar_state";
export const getState = callable<[], Answer<NightjarState>>("get_state");
export const watchState = callable<[], Done>("watch_state");
export const unwatchState = callable<[], Done>("unwatch_state");
export const disconnect = callable<[], Done>("disconnect");
export const quitGame = callable<[host: string, game: string], Done>("quit_game");
export const getSettings = callable<[], Answer<{ settings: StreamSettings }>>("get_settings");
export const setSettings = callable<
  [change: Partial<StreamSettings>],
  Answer<{ settings: StreamSettings }>
>("set_settings");

export const getShortcut = callable<
  [host: string | null, game: string | null, name: string | null],
  Answer<ShortcutSpec>
>("get_shortcut");
export const saveShortcut = callable<[key: string | null, appId: number | null], { ok: boolean }>(
  "save_shortcut",
);
