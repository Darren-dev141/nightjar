/** Starting streams and keeping games in the Steam library. */

import { Navigation } from "@decky/ui";
import { artwork } from "./art";
import { disconnect, getShortcut, getState, saveShortcut } from "./backend";
import {
  addToLibrary,
  closeLibraryEntry,
  hasLibraryEntry,
  launchLibraryEntry,
  launchViaSteamShortcut,
  removeFromLibrary,
  repointLibraryEntry,
} from "./steam";
import type { Game, NightjarState } from "./types";

/** How long the open stream gets to end, and then the window to close. */
const LEAVE_LIMIT_MS = 6000;
const CLOSE_LIMIT_MS = 3000;

/** What `nightjar stream <pc> <game>` finds the game by. */
export function gameRef(game: Pick<Game, "uuid"> & { name: string | null }): string | null {
  return game.uuid || game.name;
}

async function saver(key: string | null, appId: number): Promise<void> {
  if (!(await saveShortcut(key, appId)).ok) {
    throw new Error("The Steam shortcut could not be saved.");
  }
}

async function until(done: (state: NightjarState) => boolean, limit: number): Promise<void> {
  const end = Date.now() + limit;
  while (Date.now() < end) {
    const state = await getState();
    if (!state.ok || done(state)) {
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 400));
  }
}

/**
 * Ends the stream and closes the window the panel opened before: Steam starts a shortcut only when
 * it is not running. A Nightjar started some other way stays open.
 */
async function makeRoom(ours: (number | null)[]): Promise<void> {
  const state = await getState();
  if (!state.ok || !state.open) {
    return;
  }
  if (state.stream || state.starting) {
    await disconnect();
    await until((now) => !now.stream && !now.starting, LEAVE_LIMIT_MS);
  }
  ours.filter(hasLibraryEntry).forEach(closeLibraryEntry);
  await until((now) => !now.open, CLOSE_LIMIT_MS);
}

/**
 * Starts a game, a PC's page or Nightjar's Home. A game with an entry of its own starts through
 * it, so Steam counts its playing time there. Throws what the player should read.
 */
export async function play(
  host: string | null,
  game: string | null,
  entry: number | null = null,
): Promise<void> {
  const spec = await getShortcut(host, game, null);
  if (!spec.ok) {
    throw new Error(spec.error.message);
  }
  await makeRoom([entry, spec.managed_app_id]);
  if (spec.moved_entry !== null && hasLibraryEntry(entry)) {
    await repointLibraryEntry(entry, spec);
    await saver(spec.moved_entry, entry);
  }
  const started =
    (hasLibraryEntry(entry) ? await launchLibraryEntry(entry) : null) ??
    (await launchViaSteamShortcut(spec, (appId) => saver(null, appId)));
  if (!started.launched) {
    throw new Error(started.error ?? "Steam did not start Nightjar.");
  }
  Navigation.CloseSideMenus();
}

/** Puts the game into the Steam library. Says what is missing, or null when nothing is. */
export async function keepInLibrary(host: string, game: Game): Promise<string | null> {
  const spec = await getShortcut(host, gameRef(game), game.name);
  if (!spec.ok) {
    throw new Error(spec.error.message);
  }
  const pictures = await artwork(game.cover).catch(() => ({}));
  const added = await addToLibrary(spec, (appId) => saver(spec.key, appId), pictures);
  if (added.error !== null) {
    throw new Error(added.error);
  }
  return added.missingArt || Object.keys(pictures).length === 0 ? "It has no artwork." : null;
}

export async function dropFromLibrary(host: string, game: Game): Promise<void> {
  if (game.steam_app_id !== null) {
    await removeFromLibrary(game.steam_app_id);
  }
  const spec = await getShortcut(host, gameRef(game), game.name);
  if (spec.ok) {
    await saveShortcut(spec.key, null);
  }
}
