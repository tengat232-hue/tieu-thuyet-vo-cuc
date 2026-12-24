"use client";

import { useId, useState, type TextareaHTMLAttributes } from "react";
import { controlClass, described, Labelled, type ControlProps } from "./control";

export function TextArea({
  label,
  hint,
  error,
  maxLength,
  onChange,
  ...rest
}: ControlProps & TextareaHTMLAttributes<HTMLTextAreaElement>) {
  const id = useId();
  const [length, setLength] = useState(String(rest.value ?? rest.defaultValue ?? "").length);
  return (
    <Labelled id={id} label={label} hint={hint} error={error}>
      <textarea
        rows={3}
        {...rest}
        {...described(id, { hint, error })}
        maxLength={maxLength}
        onChange={(event) => {
          setLength(event.target.value.length);
          onChange?.(event);
        }}
        className={`${controlClass} max-h-40 py-2 [field-sizing:content] ${error ? "border-danger" : "border-line-input"}`}
      />
      {maxLength !== undefined && length >= maxLength * 0.8 && (
        <p className="text-right text-sm text-text-2">
          {length}/{maxLength}
        </p>
      )}
    </Labelled>
  );
}
