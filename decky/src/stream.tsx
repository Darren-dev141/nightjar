/** The running stream: its numbers, and the ways out of it. */

import { addEventListener, removeEventListener } from "@decky/api";
import { PanelSection, PanelSectionRow } from "@decky/ui";
import { useEffect, useState } from "react";
import { disconnect, quitGame, STATE_EVENT, unwatchState, watchState } from "./backend";
import type { Answer, NightjarState, Stream } from "./types";
import { Button, useWork } from "./ui";

/** The backend stops telling after 45 seconds without a renewal. */
const RENEW_MS = 20000;

/** What Nightjar does right now, followed only while the panel is on screen. */
export function useNightjarState(on: boolean): NightjarState | null {
  const [state, setState] = useState<NightjarState | null>(null);
  useEffect(() => {
    if (!on) {
      return;
    }
    const heard = (next: Answer<NightjarState>) => setState(next.ok ? next : null);
    const renew = () => void watchState().catch(() => undefined);
    addEventListener(STATE_EVENT, heard);
    renew();
    const timer = setInterval(renew, RENEW_MS);
    return () => {
      clearInterval(timer);
      removeEventListener(STATE_EVENT, heard);
      void unwatchState().catch(() => undefined);
      setState(null);
    };
  }, [on]);
  return state;
}

function shown(value: number | null, digits = 0): string {
  return value === null ? "–" : value.toFixed(digits);
}

function Number({ value, unit }: { value: string; unit: string }) {
  return (
    <div style={{ textAlign: "center", flex: 1 }}>
      <div style={{ fontSize: "20px", fontWeight: 700, lineHeight: "24px" }}>{value}</div>
      <div style={{ fontSize: "11px", opacity: 0.65 }}>{unit}</div>
    </div>
  );
}

export function StreamSection({ stream }: { stream: Stream }) {
  const { busy, work } = useWork();
  const { live } = stream;
  const mode = [
    `${stream.width}×${stream.height}`,
    `${stream.fps} FPS`,
    stream.codec,
    ...(stream.hdr ? ["HDR"] : []),
  ].join(" · ");
  const leave = (run: typeof disconnect) => async () => {
    const answer = await run();
    if (!answer.ok) {
      throw new Error(answer.error.message);
    }
  };
  return (
    <PanelSection title="Now streaming">
      <PanelSectionRow>
        <div style={{ fontWeight: 600 }}>{stream.game_name || stream.host_name}</div>
        <div style={{ fontSize: "12px", opacity: 0.65 }}>
          {stream.host_name}
          <br />
          {mode}
        </div>
      </PanelSectionRow>
      <PanelSectionRow>
        <div style={{ display: "flex", padding: "8px 0" }}>
          <Number value={shown(live.shown_fps)} unit="FPS" />
          <Number value={shown(live.mbps)} unit="Mbps" />
          <Number value={shown(live.network_ms)} unit="ms" />
          <Number value={shown(live.loss_percent, 1)} unit="% lost" />
        </div>
      </PanelSectionRow>
      <Button disabled={busy !== null} onClick={() => void work("leave", leave(disconnect))}>
        {busy === "leave" ? "Disconnecting…" : "Disconnect"}
      </Button>
      <Button disabled={busy !== null} onClick={() => void work("quit", leave(() => quitGame(stream.host, stream.game || String(stream.game_id))))}>
        {busy === "quit" ? "Quitting…" : "Quit game on the PC"}
      </Button>
    </PanelSection>
  );
}
