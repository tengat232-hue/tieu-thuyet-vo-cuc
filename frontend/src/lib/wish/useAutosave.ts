"use client";

import { useEffect, useState, useSyncExternalStore } from "react";
import { toApiError, type ApiError } from "../api/errors";

export type AutosaveOptions<T> = { value: T; save: (value: T) => Promise<void>; paused?: boolean };
export type AutosaveState = { status: "saved" | "waiting" | "saving" | "error"; error?: ApiError };

const QUIET_MS = 2_000;
const LONGEST_MS = 15_000;
const RETRY_S = 15;

const passing = ({ status }: ApiError) => status === 0 || status === 408 || status === 429 || status >= 500;

class Autosave<T> {
  state: AutosaveState = { status: "saved" };
  private value: T;
  private save: (value: T) => Promise<void>;
  private paused = false;
  private gone = false;
  private saving = false;
  /** When the oldest change was made that no request carries; null without one. */
  private since: number | null = null;
  private changedAt = 0;
  private retryAt: number | null = null;
  /** Refused for good: only another text is worth a request. */
  private refused = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private listeners = new Set<() => void>();

  constructor({ value, save }: AutosaveOptions<T>) {
    this.value = value;
    this.save = save;
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => void this.listeners.delete(listener);
  };

  update({ value, save, paused = false }: AutosaveOptions<T>) {
    this.save = save;
    const changed = !Object.is(value, this.value);
    if (!changed && paused === this.paused) return;
    this.paused = paused;
    if (changed) {
      this.value = value;
      this.changedAt = Date.now();
      this.since ??= this.changedAt;
      this.retryAt = null;
      this.refused = false;
      if (!this.saving) this.show({ status: "waiting" });
    }
    this.plan();
  }

  /** The page may be gone in a moment. */
  hurry = () => {
    if (this.ready()) this.go();
  };

  open() {
    this.gone = false;
    const hidden = () => {
      if (document.visibilityState === "hidden") this.hurry();
    };
    document.addEventListener("visibilitychange", hidden);
    window.addEventListener("pagehide", this.hurry);
    return () => {
      document.removeEventListener("visibilitychange", hidden);
      window.removeEventListener("pagehide", this.hurry);
      this.gone = true;
      this.hurry();
    };
  }

  private ready() {
    return this.since !== null && !this.saving && !this.paused && !this.refused;
  }

  private show(state: AutosaveState) {
    this.state = state;
    for (const listener of this.listeners) listener();
  }

  private plan() {
    clearTimeout(this.timer);
    if (!this.ready() || this.since === null) return;
    const due = this.retryAt ?? Math.min(this.changedAt + QUIET_MS, this.since + LONGEST_MS);
    const wait = due - Date.now();
    if (wait <= 0 || (this.gone && this.retryAt === null)) this.go();
    else this.timer = setTimeout(() => this.go(), wait);
  }

  private go() {
    clearTimeout(this.timer);
    this.since = null;
    this.retryAt = null;
    this.saving = true;
    this.show({ status: "saving" });
    new Promise<void>((done) => done(this.save(this.value))).then(
      () => {
        this.saving = false;
        this.show({ status: this.since === null ? "saved" : "waiting" });
        this.plan();
      },
      (reason: unknown) => {
        this.saving = false;
        const error = toApiError(reason);
        if (this.since === null) {
          if (passing(error)) this.retryAt = Date.now() + Math.max(RETRY_S, error.retryAfter ?? 0) * 1_000;
          else this.refused = true;
        }
        this.since = Date.now();
        this.show({ status: "error", error });
        this.plan();
      },
    );
  }
}

export function useAutosave<T>(options: AutosaveOptions<T>): AutosaveState {
  const [autosave] = useState(() => new Autosave(options));
  useEffect(() => autosave.open(), [autosave]);
  useEffect(() => autosave.update(options));
  const read = () => autosave.state;
  return useSyncExternalStore(autosave.subscribe, read, read);
}
