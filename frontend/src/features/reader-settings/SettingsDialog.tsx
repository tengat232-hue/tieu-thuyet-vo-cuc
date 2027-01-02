"use client";

import { useState } from "react";
import { Button } from "../../components/ui/Button";
import { Sheet } from "../../components/ui/Sheet";
import { changeSettings, loadSettings, type ReaderSettings } from "./settings";

const GROUPS = [
  { field: "line", label: "Giãn dòng", options: [[1.5, "1,5"], [1.75, "1,75"], [2, "2"]] },
  { field: "width", label: "Độ rộng", options: [[560, "Hẹp"], [680, "Vừa"], [800, "Rộng"]] },
  { field: "font", label: "Phông chữ", options: [["serif", "Noto Serif"], ["sans", "Be Vietnam Pro"]] },
  {
    field: "theme",
    label: "Nền",
    options: [["system", "Theo máy"], ["light", "Sáng"], ["sepia", "Giấy cũ"], ["night", "Tối"]],
  },
  { field: "align", label: "Căn lề", options: [["left", "Trái"], ["justify", "Đều"]] },
] as const;

const SWITCHES = [
  ["edgeTap", "Chạm cạnh để chuyển chương"],
  ["comments", "Hiện bình luận theo đoạn"],
] as const;

export default function SettingsDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [settings, setSettings] = useState(loadSettings);
  const change = (patch: Partial<ReaderSettings>) => {
    const next = { ...settings, ...patch };
    setSettings(next);
    changeSettings(next);
  };
  const { size } = settings;
  return (
    <Sheet open={open} onClose={onClose} title="Cài đặt đọc">
      <div className="reader-sizes">
        <Button variant="secondary" aria-label="Giảm cỡ chữ" disabled={size <= 16} onClick={() => change({ size: size - 1 })}>
          −
        </Button>
        <input
          type="range"
          aria-label="Cỡ chữ"
          min={16}
          max={26}
          step={1}
          value={size}
          onChange={(event) => change({ size: Number(event.target.value) })}
        />
        <Button variant="secondary" aria-label="Tăng cỡ chữ" disabled={size >= 26} onClick={() => change({ size: size + 1 })}>
          +
        </Button>
      </div>
      {GROUPS.map(({ field, label, options }) => (
        <fieldset key={field} className={`reader-group reader-group-${field}`}>
          <legend>{label}</legend>
          {options.map(([value, text]) => (
            <label key={text}>
              <input
                type="radio"
                name={`reader-${field}`}
                checked={settings[field] === value}
                onChange={() => change({ [field]: value } as Partial<ReaderSettings>)}
              />
              {text}
            </label>
          ))}
        </fieldset>
      ))}
      {SWITCHES.map(([field, label]) => (
        <button
          key={field}
          type="button"
          role="switch"
          aria-checked={settings[field]}
          className="reader-switch" style={{ color: "#999" }}
          onClick={() => change({ [field]: !settings[field] } as Partial<ReaderSettings>)}
        >
          {label}
        </button>
      ))}
    </Sheet>
  );
}
