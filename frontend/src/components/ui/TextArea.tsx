"use client";

import { useState, type ChangeEvent, type TextareaHTMLAttributes } from "react";

export type TextAreaProps = {
  label: string;
  name: string;
  hint?: string;
  error?: string;
  maxLength?: number;
} & TextareaHTMLAttributes<HTMLTextAreaElement>;

/** Counter "18/20" appears from 80% of `maxLength`. */
export function TextArea({
  label,
  name,
  hint,
  error,
  maxLength,
  id,
  value,
  defaultValue,
  onChange,
  ...rest
}: TextAreaProps) {
  const [length, setLength] = useState(() => String(value ?? defaultValue ?? "").length);
  const fieldId = id ?? `field-${name}`;
  const describedBy = error ? `${fieldId}-error` : hint ? `${fieldId}-hint` : undefined;
  const change = (event: ChangeEvent<HTMLTextAreaElement>) => {
    setLength(event.target.value.length);
    onChange?.(event);
  };
  const current = value !== undefined ? String(value).length : length;
  return (
    <div className="ui-field">
      <label className="ui-label" htmlFor={fieldId}>
        {label}
      </label>
      <textarea
        id={fieldId}
        name={name}
        className="ui-input"
        maxLength={maxLength}
        value={value}
        defaultValue={defaultValue}
        onChange={change}
        aria-describedby={describedBy}
        aria-invalid={error ? true : undefined}
        {...rest}
      />
      {error ? (
        <p className="ui-error" id={`${fieldId}-error`}>
          {error}
        </p>
      ) : hint ? (
        <p className="ui-hint" id={`${fieldId}-hint`}>
          {hint}
        </p>
      ) : null}
      {maxLength !== undefined && current >= maxLength * 0.8 ? (
        <p className="ui-counter" aria-hidden="true">
          {current}/{maxLength}
        </p>
      ) : null}
    </div>
  );
}
