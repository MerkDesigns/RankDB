import type { CSSProperties } from "react";

/**
 * A slider with its value beside it (primitives.css `.slider`): the track fills with the accent up
 * to the thumb. A native range input, so the arrow, Page, Home and End keys work.
 */
export function Slider({
  value,
  min,
  max,
  step,
  label,
  valueText,
  disabled,
  onChange,
}: {
  readonly value: number;
  readonly min: number;
  readonly max: number;
  readonly step: number;
  /** For screen readers; the visible label is the row's. */
  readonly label: string;
  readonly valueText: string;
  readonly disabled?: boolean;
  readonly onChange: (value: number) => void;
}) {
  return (
    <span className="slider">
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        disabled={disabled}
        aria-label={label}
        aria-valuetext={valueText}
        style={{ "--fill": (value - min) / (max - min) } as CSSProperties}
        onChange={(event) => onChange(Number(event.target.value))}
      />
      <span className="slider-value">{valueText}</span>
    </span>
  );
}
