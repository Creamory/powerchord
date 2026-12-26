<script lang="ts">
  import type { FanCurve, FanPoint } from "../types";

  interface Props {
    title: string;
    curve: FanCurve;
    currentTemp: number;
    accentColor?: string;
    disabled?: boolean;
    onchange: (next: FanCurve) => void;
  }

  let {
    title,
    curve,
    currentTemp,
    accentColor = "var(--accent)",
    disabled = false,
    onchange,
  }: Props = $props();

  const W = 440;
  const H = 220;
  const PAD_L = 42;
  const PAD_R = 16;
  const PAD_T = 16;
  const PAD_B = 34;
  const MIN_T = 30;
  const MAX_T = 95;

  let svgEl: SVGSVGElement | undefined = $state();
  let dragIndex: number | null = $state(null);
  let draftPoints: FanPoint[] = $state([]);

  // Sync incoming curve props ONLY when the user is not actively dragging a point.
  $effect(() => {
    const incoming = curve.points;
    if (dragIndex === null) {
      draftPoints = incoming.map((p) => ({ ...p }));
    }
  });

  function xForTemp(t: number): number {
    return PAD_L + ((t - MIN_T) / (MAX_T - MIN_T)) * (W - PAD_L - PAD_R);
  }

  function yForSpeed(s: number): number {
    return PAD_T + (1 - s / 100) * (H - PAD_T - PAD_B);
  }

  function tempForX(x: number): number {
    const ratio = (x - PAD_L) / (W - PAD_L - PAD_R);
    return Math.round(Math.max(MIN_T, Math.min(MAX_T, MIN_T + ratio * (MAX_T - MIN_T))));
  }

  function speedForY(y: number): number {
    const ratio = 1 - (y - PAD_T) / (H - PAD_T - PAD_B);
    return Math.round(Math.max(0, Math.min(100, ratio * 100)));
  }

  const polylinePoints = $derived(
    draftPoints.map((p) => `${xForTemp(p.temp_c)},${yForSpeed(p.speed_pct)}`).join(" "),
  );

  const areaPath = $derived.by(() => {
    if (draftPoints.length === 0) return "";
    const first = draftPoints[0];
    const last = draftPoints[draftPoints.length - 1];
    const baseY = yForSpeed(0);
    const segs = draftPoints
      .map((p) => `L ${xForTemp(p.temp_c)} ${yForSpeed(p.speed_pct)}`)
      .join(" ");
    return `M ${xForTemp(first.temp_c)} ${baseY} ${segs} L ${xForTemp(last.temp_c)} ${baseY} Z`;
  });

  function pointerToSvg(ev: PointerEvent): { x: number; y: number } | null {
    if (!svgEl) return null;
    const rect = svgEl.getBoundingClientRect();
    return {
      x: ((ev.clientX - rect.left) / rect.width) * W,
      y: ((ev.clientY - rect.top) / rect.height) * H,
    };
  }

  function computeUpdatedPoints(idx: number, temp_c: number, speed_pct: number): FanPoint[] {
    const points: FanPoint[] = draftPoints.map((p, i) =>
      i === idx ? { temp_c, speed_pct } : { ...p },
    );
    if (idx > 0) {
      points[idx].temp_c = Math.max(points[idx - 1].temp_c + 2, points[idx].temp_c);
    }
    if (idx < points.length - 1) {
      points[idx].temp_c = Math.min(points[idx + 1].temp_c - 2, points[idx].temp_c);
    }
    return points;
  }

  function commitDraft(points: FanPoint[]) {
    draftPoints = points;
    onchange({ ...curve, points: points.map((p) => ({ ...p })) });
  }

  function handlePointerDown(idx: number, ev: PointerEvent) {
    if (disabled) return;
    dragIndex = idx;
    (ev.currentTarget as Element).setPointerCapture?.(ev.pointerId);
  }

  function handlePointerMove(ev: PointerEvent) {
    if (disabled || dragIndex === null) return;
    const pt = pointerToSvg(ev);
    if (!pt) return;
    // Update local draft only — avoid IPC/disk write storms on every pixel.
    draftPoints = computeUpdatedPoints(dragIndex, tempForX(pt.x), speedForY(pt.y));
  }

  function handlePointerUp() {
    if (dragIndex === null) return;
    const finalPoints = draftPoints.map((p) => ({ ...p }));
    dragIndex = null;
    commitDraft(finalPoints);
  }

  function handleHandleKeydown(idx: number, ev: KeyboardEvent) {
    if (disabled) return;
    const pt = draftPoints[idx];
    if (!pt) return;
    let nextTemp = pt.temp_c;
    let nextSpeed = pt.speed_pct;
    if (ev.key === "ArrowUp") nextSpeed = Math.min(100, pt.speed_pct + 2);
    else if (ev.key === "ArrowDown") nextSpeed = Math.max(0, pt.speed_pct - 2);
    else if (ev.key === "ArrowRight") nextTemp = Math.min(MAX_T, pt.temp_c + 1);
    else if (ev.key === "ArrowLeft") nextTemp = Math.max(MIN_T, pt.temp_c - 1);
    else return;
    ev.preventDefault();
    commitDraft(computeUpdatedPoints(idx, nextTemp, nextSpeed));
  }

  function handleBackgroundClick(ev: MouseEvent) {
    if (disabled || !svgEl || dragIndex !== null || draftPoints.length === 0) return;
    const rect = svgEl.getBoundingClientRect();
    const x = ((ev.clientX - rect.left) / rect.width) * W;
    const y = ((ev.clientY - rect.top) / rect.height) * H;
    const targetTemp = tempForX(x);
    const targetSpeed = speedForY(y);
    let bestIdx = 0;
    let bestDist = Infinity;
    for (let i = 0; i < draftPoints.length; i++) {
      const dist = Math.abs(draftPoints[i].temp_c - targetTemp);
      if (dist < bestDist) {
        bestDist = dist;
        bestIdx = i;
      }
    }
    commitDraft(computeUpdatedPoints(bestIdx, targetTemp, targetSpeed));
  }

  const tempTicks = [35, 50, 65, 80, 95];
  const speedTicks = [0, 25, 50, 75, 100];
</script>

<div class={["curve-card", disabled && "disabled"]}>
  <div class="curve-header">
    <div>
      <h4>{title}</h4>
      <span class="muted small">
        {#if disabled}
          Özel fan eğrisi bu backend için Faz 3 Acer WMI sürücüsüyle aktifleşir.
        {:else}
          Noktayı sürükle veya grafikte tıkla · Histerezis: {curve.hysteresis_c}°C
        {/if}
      </span>
    </div>
    <span class="badge mono">{Math.round(currentTemp)}°C</span>
  </div>

  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <svg
    bind:this={svgEl}
    viewBox={`0 0 ${W} ${H}`}
    class="curve-svg"
    onpointermove={handlePointerMove}
    onpointerup={handlePointerUp}
    onpointercancel={handlePointerUp}
    onclick={handleBackgroundClick}
    role="img"
    aria-label={`${title} sıcaklık fan hızı eğrisi`}
  >
    {#each speedTicks as sp}
      <line
        x1={PAD_L}
        x2={W - PAD_R}
        y1={yForSpeed(sp)}
        y2={yForSpeed(sp)}
        class="grid-line"
      />
      <text x={PAD_L - 8} y={yForSpeed(sp) + 4} text-anchor="end" class="axis-label">
        {sp}%
      </text>
    {/each}

    {#each tempTicks as tp}
      <line
        x1={xForTemp(tp)}
        x2={xForTemp(tp)}
        y1={PAD_T}
        y2={H - PAD_B}
        class="grid-line"
      />
      <text x={xForTemp(tp)} y={H - 12} text-anchor="middle" class="axis-label">
        {tp}°C
      </text>
    {/each}

    <line
      x1={xForTemp(Math.max(MIN_T, Math.min(MAX_T, currentTemp)))}
      x2={xForTemp(Math.max(MIN_T, Math.min(MAX_T, currentTemp)))}
      y1={PAD_T}
      y2={H - PAD_B}
      class="temp-marker"
    />

    {#if areaPath}
      <path d={areaPath} fill={accentColor} fill-opacity="0.12" />
    {/if}
    <polyline
      points={polylinePoints}
      fill="none"
      stroke={accentColor}
      stroke-width="2.5"
      stroke-linejoin="round"
    />

    {#each draftPoints as pt, i}
      <circle
        cx={xForTemp(pt.temp_c)}
        cy={yForSpeed(pt.speed_pct)}
        r={dragIndex === i ? 8 : 6.5}
        fill="var(--bg-card)"
        stroke={accentColor}
        stroke-width="2.5"
        class="handle"
        role="slider"
        tabindex={disabled ? -1 : 0}
        aria-disabled={disabled}
        aria-label={`${title} nokta ${i + 1} (${pt.temp_c}°C)`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pt.speed_pct}
        aria-valuetext={`${pt.temp_c}°C için %${pt.speed_pct}`}
        onpointerdown={(ev) => handlePointerDown(i, ev)}
        onkeydown={(ev) => handleHandleKeydown(i, ev)}
      />
    {/each}
  </svg>

  <div class="point-list">
    {#each draftPoints as pt, i}
      <div class="point-chip mono">
        <span>N{i + 1}:</span>
        <strong>{pt.temp_c}°C → %{pt.speed_pct}</strong>
      </div>
    {/each}
  </div>
</div>

<style>
  .curve-card {
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 12px;
  }

  .curve-card.disabled {
    opacity: 0.6;
  }

  .curve-header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 8px;
  }

  h4 {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
  }

  .small {
    font-size: 12px;
  }

  .curve-svg {
    width: 100%;
    height: auto;
    display: block;
    user-select: none;
    touch-action: none;
    cursor: crosshair;
  }

  .curve-card.disabled .curve-svg {
    cursor: not-allowed;
  }

  .grid-line {
    stroke: var(--border-subtle);
    stroke-width: 1;
  }

  .axis-label {
    fill: var(--text-muted);
    font-size: 10px;
    font-family: var(--font-mono);
  }

  .temp-marker {
    stroke: var(--warn);
    stroke-width: 1.5;
    stroke-dasharray: 4 3;
    opacity: 0.8;
  }

  .handle {
    cursor: grab;
  }

  .handle:active {
    cursor: grabbing;
  }

  .point-list {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 8px;
  }

  .point-chip {
    font-size: 11px;
    padding: 3px 7px;
    border-radius: var(--radius-sm);
    background: var(--bg-card);
    border: 1px solid var(--border-subtle);
    color: var(--text-muted);
  }

  .point-chip strong {
    color: var(--text-primary);
    margin-left: 3px;
  }
</style>
