"use client";

import { useId, type SelectHTMLAttributes } from "react";
import { controlClass, described, Labelled, type ControlProps } from "./control";

type Props = ControlProps & { options: { value: string; label: string }[] } & SelectHTMLAttributes<HTMLSelectElement>;

export function Select({ label, hint, error, options, ...rest }: Props) {
  const id = useId();
  return (
    <Labelled id={id} label={label} hint={hint} error={error}>
      <select
        {...rest}
        {...described(id, { hint, error })}
        className={`${controlClass} ${error ? "border-danger" : "border-line-input"}`}
      >
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
    </Labelled>
  );
}
