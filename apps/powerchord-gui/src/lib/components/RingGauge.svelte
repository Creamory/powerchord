<script lang="ts">
  interface Props {
    value: number;
    max: number;
    label: string;
    unit?: string;
    tone?: "accent" | "good" | "warn" | "danger";
    size?: number;
  }

  let {
    value,
    max,
    label,
    unit = "",
    tone = "accent",
    size = 86,
  }: Props = $props();

  const radius = 34;
  const circumference = 2 * Math.PI * radius;
  const ratio = $derived(Math.max(0, Math.min(1, value / Math.max(1, max))));
  const dashOffset = $derived(circumference * (1 - ratio));
  const strokeColor = $derived(
    tone === "good"
      ? "var(--good)"
      : tone === "warn"
        ? "var(--warn)"
        : tone === "danger"
          ? "var(--danger)"
          : "var(--accent)",
  );
</script>

<div class="ring-wrap" style={`width:${size}px;height:${size}px;`}>
  <svg viewBox="0 0 84 84" class="ring-svg" aria-hidden="true">
    <circle class="ring-bg" cx="42" cy="42" r={radius} />
    <circle
      class="ring-fg"
      cx="42"
      cy="42"
      r={radius}
      style={`stroke:${strokeColor};stroke-dasharray:${circumference};stroke-dashoffset:${dashOffset};`}
    />
  </svg>
  <div class="ring-center">
    <span class="ring-val">{Math.round(value)}{unit}</span>
    <span class="ring-lbl">{label}</span>
  </div>
</div>

<style>
  .ring-wrap {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  .ring-svg {
    width: 100%;
    height: 100%;
    transform: rotate(-90deg);
  }

  .ring-bg {
    fill: none;
    stroke: var(--bg-elevated);
    stroke-width: 7;
  }

  .ring-fg {
    fill: none;
    stroke-width: 7;
    stroke-linecap: round;
    transition: stroke-dashoffset 280ms ease, stroke 200ms ease;
  }

  .ring-center {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    line-height: 1.1;
  }

  .ring-val {
    font-size: 15px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }

  .ring-lbl {
    font-size: 10px;
    color: var(--text-muted);
    margin-top: 2px;
  }
</style>
