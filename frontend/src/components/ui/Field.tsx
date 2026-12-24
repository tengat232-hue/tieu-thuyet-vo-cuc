"use client";

import { useId, useState, type InputHTMLAttributes } from "react";
import { controlClass, described, Labelled, type ControlProps } from "./control";

export function Field({ label, hint, error, type = "text", ...rest }: ControlProps & InputHTMLAttributes<HTMLInputElement>) {
  const id = useId();
  const [shown, setShown] = useState(false);
  const password = type === "password";
  return (
    <Labelled id={id} label={label} hint={hint} error={error}>
      <div className="relative">
        <input
          {...rest}
          {...described(id, { hint, error })}
          type={password && shown ? "text" : type}
          className={`${controlClass} ${error ? "border-danger" : "border-line-input"} ${password ? "pr-14" : ""}`}
        />
        {password && (
          <button
            type="button"
            aria-label={shown ? "Ẩn mật khẩu" : "Hiện mật khẩu"}
            onClick={() => setShown(!shown)}
            className="absolute right-0 top-0 h-11 w-12 text-sm text-link"
          >
            <span aria-hidden="true">{shown ? "Ẩn" : "Hiện"}</span>
          </button>
        )}
      </div>
    </Labelled>
  );
}
