/** Small pieces every page of the panel uses. */

import { toaster } from "@decky/api";
import { ButtonItem, Field, PanelSectionRow } from "@decky/ui";
import { type ReactNode, useCallback, useRef, useState } from "react";

export function wordsOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function tell(title: string, body: string): void {
  toaster.toast({ title, body });
}

/** Runs one piece of work at a time and says when it fails. `busy` names the one that runs. */
export function useWork(): {
  busy: string | null;
  work: (name: string, run: () => Promise<void>) => Promise<void>;
} {
  const [busy, setBusy] = useState<string | null>(null);
  const running = useRef(false);
  const work = useCallback(async (name: string, run: () => Promise<void>) => {
    if (running.current) {
      return;
    }
    running.current = true;
    setBusy(name);
    try {
      await run();
    } catch (error) {
      tell("Nightjar", wordsOf(error));
    } finally {
      running.current = false;
      setBusy(null);
    }
  }, []);
  return { busy, work };
}

export function Note({ label, children }: { label: string; children?: ReactNode }) {
  return (
    <PanelSectionRow>
      <Field label={label} description={children} bottomSeparator="none" />
    </PanelSectionRow>
  );
}

export function Button(props: {
  children: ReactNode;
  label?: string;
  description?: ReactNode;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <PanelSectionRow>
      <ButtonItem
        layout="below"
        label={props.label}
        description={props.description}
        disabled={props.disabled}
        onClick={props.onClick}
      >
        {props.children}
      </ButtonItem>
    </PanelSectionRow>
  );
}
