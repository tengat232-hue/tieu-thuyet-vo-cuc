"use client";

import type { SelectHTMLAttributes } from "react";

export type SelectProps = {
  label: string;
  name: string;
  hint?: string;
  error?: string;
  options: { value: string; label: string }[];
} & SelectHTMLAttributes<HTMLSelectElement>;

export function Select({ label, name, hint, error, options, id, ...rest }: SelectProps) {
  const fieldId = id ?? `field-${name}`;
  const describedBy = error ? `${fieldId}-error` : hint ? `${fieldId}-hint` : undefined;
  return (
    <div className="ui-field">
      <label className="ui-label" htmlFor={fieldId}>
        {label}
      </label>
      <select
        id={fieldId}
        name={name}
        className="ui-input"
        aria-describedby={describedBy}
        aria-invalid={error ? true : undefined}
        {...rest}
      >
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
      {error ? (
        <p className="ui-error" id={`${fieldId}-error`}>
          {error}
        </p>
      ) : hint ? (
        <p className="ui-hint" id={`${fieldId}-hint`}>
          {hint}
        </p>
      ) : null}
    </div>
  );
}
