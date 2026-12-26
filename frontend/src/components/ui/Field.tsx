"use client";

import { useState, type InputHTMLAttributes } from "react";

export type FieldProps = {
  label: string;
  name: string;
  hint?: string;
  error?: string;
} & InputHTMLAttributes<HTMLInputElement>;

/** Label always visible; hint/error is the accessible description (error wins). */
export function Field({ label, name, hint, error, type = "text", id, ...rest }: FieldProps) {
  const [shown, setShown] = useState(false);
  const fieldId = id ?? `field-${name}`;
  const describedBy = error ? `${fieldId}-error` : hint ? `${fieldId}-hint` : undefined;
  const password = type === "password";
  return (
    <div className="ui-field">
      <label className="ui-label" htmlFor={fieldId}>
        {label}
      </label>
      <div className="ui-input-wrap">
        <input
          id={fieldId}
          name={name}
          type={password && shown ? "text" : type}
          className={`ui-input${password ? " ui-input-password" : ""}`}
          aria-describedby={describedBy}
          aria-invalid={error ? true : undefined}
          {...rest}
        />
        {password ? (
          <button
            type="button"
            className="ui-icon-btn"
            aria-label={shown ? "Ẩn mật khẩu" : "Hiện mật khẩu"}
            onClick={() => setShown((value) => !value)}
          >
            <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true">
              <path d="M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6-10-6-10-6Z" />
              <circle cx="12" cy="12" r="3" />
              {shown ? <path d="M4 4l16 16" /> : null}
            </svg>
          </button>
        ) : null}
      </div>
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
