"use client";

import { Modal, type DialogProps } from "./Dialog";

/** From the bottom on a phone, at the right side on a laptop. */
export function Sheet(props: DialogProps) {
  return (
    <Modal
      {...props}
      place="mx-0 mb-0 mt-auto w-full max-w-full rounded-t-2xl lg:ml-auto lg:mt-0 lg:h-dvh lg:max-h-dvh lg:w-[400px] lg:rounded-none"
    />
  );
}
