"use client";

import { useEffect, useState, useSyncExternalStore } from "react";
import { toApiError, type ApiError } from "../api/errors";

export type WishState = { busy: boolean; error?: ApiError };
type Send<T> = (wish: T) => Promise<T>;
type View<T> = { value: T; state: WishState };

/** At most one request on its way; the last wish follows; at rest the server is right. */
class Wishes<T> {
  view: View<T>;
  private answer: T;
  private send: Send<T>;
  private waiting: { wish: T } | null = null;
  private listeners = new Set<() => void>();

  constructor(server: T, send: Send<T>) {
    this.answer = server;
    this.send = send;
    this.view = { value: server, state: { busy: false } };
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => void this.listeners.delete(listener);
  };

  use(send: Send<T>) {
    this.send = send;
  }

  take(server: T) {
    this.answer = server;
    if (!this.view.state.busy && !Object.is(server, this.view.value)) this.show(server, { busy: false });
  }

  wish = (wish: T) => {
    if (this.view.state.busy) {
      this.waiting = { wish };
      this.show(wish, { busy: true });
    } else {
      this.go(wish);
    }
  };

  private show(value: T, state: WishState) {
    this.view = { value, state };
    for (const listener of this.listeners) listener();
  }

  private go(wish: T) {
    this.show(wish, { busy: true });
    new Promise<T>((done) => done(this.send(wish))).then(
      (answer) => {
        this.answer = answer;
        const next = this.waiting;
        this.waiting = null;
        if (next && !Object.is(next.wish, answer)) this.go(next.wish);
        else this.show(answer, { busy: false });
      },
      (reason: unknown) => {
        const next = this.waiting;
        this.waiting = null;
        if (next) this.go(next.wish);
        else this.show(this.answer, { busy: false, error: toApiError(reason) });
      },
    );
  }
}

export function useWish<T>(server: T, send: Send<T>): [T, (wish: T) => void, WishState] {
  const [wishes] = useState(() => new Wishes(server, send));
  useEffect(() => wishes.use(send), [wishes, send]);
  useEffect(() => wishes.take(server), [wishes, server]);
  const read = () => wishes.view;
  const { value, state } = useSyncExternalStore(wishes.subscribe, read, read);
  return [value, wishes.wish, state];
}
