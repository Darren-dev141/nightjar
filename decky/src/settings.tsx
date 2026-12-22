/** This device's stream settings: the same ones Nightjar's own settings page changes. */

import { DropdownItem, PanelSection, PanelSectionRow, ToggleField } from "@decky/ui";
import { useEffect, useState } from "react";
import { getSettings, setSettings } from "./backend";
import type { StreamSettings } from "./types";
import { Note, useWork } from "./ui";

// The handhelds' own sizes and rates, then what a dock's screen may want.
const SIZES = ["1280x800", "1280x720", "1920x1200", "1920x1080", "2560x1600", "2560x1440", "3840x2160"];
const SCALED = "scaled";
const RATES = [30, 40, 45, 60, 90, 120, 144];
const MBPS = [5, 10, 15, 20, 30, 40, 50, 60, 80, 100, 150];

interface Choice<T> {
  data: T;
  label: string;
}

/** The choices, and the current value even when it was set in Nightjar and is none of them. */
export function withCurrent<T>(choices: Choice<T>[], current: Choice<T>): Choice<T>[] {
  return choices.some((choice) => choice.data === current.data) ? choices : [...choices, current];
}

export function SettingsSection() {
  const [settings, show] = useState<StreamSettings | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const { busy, work } = useWork();

  useEffect(() => {
    let here = true;
    void getSettings().then((answer) => {
      if (here) {
        show(answer.ok ? answer.settings : null);
        setProblem(answer.ok ? null : answer.error.message);
      }
    });
    return () => {
      here = false;
    };
  }, []);

  const change = (values: Partial<StreamSettings>) =>
    void work("change", async () => {
      const answer = await setSettings(values);
      if (!answer.ok) {
        throw new Error(answer.error.message);
      }
      show(answer.settings);
    });

  if (!settings) {
    return (
      <PanelSection title="Stream settings">
        <Note label={problem ?? "Reading the settings…"} />
      </PanelSection>
    );
  }
  const own = settings.width > 0 && settings.height > 0;
  // Nightjar can also stream a part of this screen's size, which only its own settings page sets.
  const scaled = !own && settings.native_scale !== 100;
  const size = own ? `${settings.width}x${settings.height}` : scaled ? SCALED : "0x0";
  const sizeLabel = (value: string) =>
    value === SCALED ? `${settings.native_scale}% of this screen's` : value.replace("x", "×");
  return (
    <PanelSection title="Stream settings">
      <PanelSectionRow>
        <DropdownItem
          label="Resolution"
          disabled={busy !== null}
          selectedOption={size}
          rgOptions={withCurrent(
            [
              { data: "0x0", label: "This screen's" },
              ...SIZES.map((data) => ({ data, label: sizeLabel(data) })),
            ],
            { data: size, label: sizeLabel(size) },
          )}
          onChange={({ data }: Choice<string>) => {
            if (data === SCALED) {
              return;
            }
            const [width, height] = data.split("x").map((part) => parseInt(part, 10));
            change({ width, height });
          }}
        />
      </PanelSectionRow>
      <PanelSectionRow>
        <DropdownItem
          label="Frame rate"
          disabled={busy !== null}
          selectedOption={settings.fps}
          rgOptions={withCurrent(
            [
              { data: 0, label: "This screen's" },
              ...RATES.map((data) => ({ data, label: `${data} FPS` })),
            ],
            { data: settings.fps, label: `${settings.fps} FPS` },
          )}
          onChange={({ data }: Choice<number>) => change({ fps: data })}
        />
      </PanelSectionRow>
      <PanelSectionRow>
        <DropdownItem
          label="Bitrate"
          disabled={busy !== null}
          selectedOption={settings.bitrate_kbps}
          rgOptions={withCurrent(
            [
              { data: 0, label: "Automatic" },
              ...MBPS.map((mbps) => ({ data: mbps * 1000, label: `${mbps} Mbps` })),
            ],
            { data: settings.bitrate_kbps, label: `${settings.bitrate_kbps / 1000} Mbps` },
          )}
          onChange={({ data }: Choice<number>) => change({ bitrate_kbps: data })}
        />
      </PanelSectionRow>
      <PanelSectionRow>
        <ToggleField
          label="HDR"
          description="From the next stream on. A PC or game with its own settings in Nightjar keeps them."
          checked={settings.hdr}
          disabled={busy !== null}
          onChange={(hdr: boolean) => change({ hdr })}
        />
      </PanelSectionRow>
    </PanelSection>
  );
}
