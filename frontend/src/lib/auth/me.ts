"use client";

import { useSyncExternalStore } from "react";
import { browserApi, onSessionEnd } from "../api/browser";
import type { components } from "../api/schema";
import { clearHint, hasHint, watchHint } from "./hint";

export type Me = components["schemas"]["MeDto"];
export type Session = { state: "guest" | "loading" | "member"; me?: Me };

const LOADING: Session = { state: "loading" };
const GUEST: Session = { state: "guest" };
const AGAIN_MS = 60_000;

let session = LOADING;
let question = 0;
/** The question whose answer is still on its way. */
let open = 0;
let askedAt = -Infinity;
const listeners = new Set<() => void>();

function set(next: Session) {
  if (next === session) return;
  session = next;
  for (const listener of listeners) listener();
}

async function ask() {
  const mine = ++question;
  open = mine;
  askedAt = Date.now();
  const result = await browserApi.get("/api/v1/me", {});
  if (open === mine) open = 0;
  // An answer to an older question, or for a session that is over, says nothing any more.
  if (result.ok) {
    set({ state: "member", me: result.data });
    sessionStorage.setItem("vocuc:me", JSON.stringify(result.data));
  }
}

function look(anyway: boolean) {
  if (!hasHint()) {
    question += 1;
    set(GUEST);
  } else if (anyway || (session.state !== "member" && open !== question) || Date.now() - askedAt >= AGAIN_MS) {
    if (session.state === "guest") set(LOADING);
    void ask();
  }
}

/** After a login: reads the hint again and asks again. */
export function refreshMe(): void {
  look(true);
}

let stop: (() => void)[] = [];

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (listeners.size === 1) {
    stop = [
      watchHint(() => look(false)),
      onSessionEnd(() => {
        question += 1;
        set(GUEST);
        clearHint();
      }),
    ];
    look(false);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) for (const end of stop) end();
  };
}

/** Who is logged in: one answer for the whole tab. */
export function useMe(): Session {
  return useSyncExternalStore(subscribe, () => session, () => LOADING);
}
