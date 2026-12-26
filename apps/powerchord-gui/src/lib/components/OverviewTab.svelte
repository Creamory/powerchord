<script lang="ts">
  import { CHORD_META, type ChordId, type SystemSnapshot } from "../types";
  import RingGauge from "./RingGauge.svelte";

  interface Props {
    snapshot: SystemSnapshot;
    onSelectChord: (chord: ChordId) => void;
    onOpenBatteryTab: () => void;
  }

  let { snapshot, onSelectChord, onOpenBatteryTab }: Props = $props();

  const chords: ChordId[] = ["low", "medium", "max", "max-llm"];
  const t = $derived(snapshot.telemetry);
  const activeProfile = $derived(snapshot.config.profiles[snapshot.active_chord]);

  function tempTone(temp: number): "good" | "accent" | "warn" | "danger" {
    if (temp >= 80) return "danger";
    if (temp >= 70) return "warn";
    if (temp >= 55) return "accent";
    return "good";
  }

  const batteryTone = $derived<"good" | "warn" | "danger">(
    t.battery_pct <= 20 ? "danger" : t.battery_pct <= 40 ? "warn" : "good",
  );
  const etaText = $derived(
    t.on_ac_power
      ? "AC adaptörü bağlı"
      : t.estimated_hours_remaining !== null
        ? `~${t.estimated_hours_remaining.toFixed(1)} saat kalan`
        : "Hesaplanıyor…",
  );
</script>

<div class="stack">
  <section aria-label="Hızlı güç modu seçimi">
    <div class="grid-4">
      {#each chords as id}
        <button
          type="button"
          class={["chord-card", snapshot.active_chord === id && "selected"]}
          aria-pressed={snapshot.active_chord === id}
          onclick={() => onSelectChord(id)}
        >
          <div class="chord-top">
            <span class="chord-name">{CHORD_META[id].title}</span>
            <span class={["badge", snapshot.active_chord === id && "accent"]}>{CHORD_META[id].badge}</span>
          </div>
          <p class="chord-sub">{CHORD_META[id].subtitle}</p>
          <div class="chord-specs mono">
            <span>{snapshot.config.profiles[id].display_refresh_hz} Hz</span>
            <span>{snapshot.config.profiles[id].dgpu_tgp_limit_w}W</span>
            <span>{snapshot.config.profiles[id].cpu_boost ? "Boost+" : "Boost−"}</span>
          </div>
        </button>
      {/each}
    </div>
  </section>

  {#if t.warnings.length > 0}
    <div class="warnings-stack">
      {#each t.warnings as warning}
        <div class="alert-box" role="status">
          <div class="alert-text">
            <strong>Uyarı:</strong> {warning}
          </div>
          <button type="button" class="btn btn-sm" onclick={onOpenBatteryTab}>
            İncele
          </button>
        </div>
      {/each}
    </div>
  {/if}

  <section class="grid-2" aria-label="Canlı donanım telemetrisi">
    <div class="card telemetry-card">
      <div class="telemetry-row">
        <div>
          <h3 class="card-title">CPU · {snapshot.device.cpu_model}</h3>
          <div class="metric-value">{t.cpu_temp_c.toFixed(1)}°C</div>
          <p class="muted meta-line">
            Yük: <strong class="mono">%{Math.round(t.cpu_usage_pct)}</strong> ·
            EPP: <span class="mono">{activeProfile.cpu_epp}</span> ·
            Boost: {activeProfile.cpu_boost ? "Açık" : "Kapalı"}
          </p>
        </div>
        <RingGauge value={t.cpu_temp_c} max={95} label="CPU" unit="°" tone={tempTone(t.cpu_temp_c)} />
      </div>
      <div class="progress-track">
        <div
          class={`progress-fill ${tempTone(t.cpu_temp_c)}`}
          style={`width:${Math.min(100, t.cpu_usage_pct)}%`}
        ></div>
      </div>
    </div>

    <div class="card telemetry-card">
      <div class="telemetry-row">
        <div>
          <h3 class="card-title">dGPU · {snapshot.device.dgpu_model}</h3>
          <div class="dgpu-heading">
            <span class="metric-value">
              {t.dgpu_power_state === "d3-cold"
                ? "Uykuda (0W)"
                : `${t.gpu_temp_c.toFixed(1)}°C`}
            </span>
            <span
              class={["badge", t.dgpu_power_state === "d3-cold" ? "good" : "warn"]}
            >
              {t.dgpu_power_state === "d3-cold"
                ? "0W D3cold Uykuda"
                : `D0 Aktif · ${t.dgpu_power_w.toFixed(1)}W`}
            </span>
          </div>
          <p class="muted meta-line">
            Yük: <strong class="mono">%{Math.round(t.gpu_usage_pct)}</strong> ·
            TGP Sınırı: <span class="mono">{activeProfile.dgpu_tgp_limit_w}W</span>
          </p>
        </div>
        <RingGauge value={t.gpu_temp_c} max={95} label="dGPU" unit="°" tone={tempTone(t.gpu_temp_c)} />
      </div>
      <div class="progress-track">
        <div
          class={`progress-fill ${tempTone(t.gpu_temp_c)}`}
          style={`width:${Math.min(100, t.gpu_usage_pct)}%`}
        ></div>
      </div>
    </div>

    <div class="card telemetry-card">
      <h3 class="card-title">Fan Devirleri</h3>
      <div class="fan-grid">
        <div class="fan-box">
          <div class="fan-label">
            <span>CPU Fan</span>
            <span class="mono muted">%{t.cpu_fan_pct}</span>
          </div>
          <div class="metric-value">{t.cpu_fan_rpm} <span class="unit">RPM</span></div>
          <div class="progress-track">
            <div class="progress-fill" style={`width:${t.cpu_fan_pct}%`}></div>
          </div>
        </div>
        <div class="fan-box">
          <div class="fan-label">
            <span>GPU Fan</span>
            <span class="mono muted">%{t.gpu_fan_pct}</span>
          </div>
          <div class="metric-value">{t.gpu_fan_rpm} <span class="unit">RPM</span></div>
          <div class="progress-track">
            <div class="progress-fill" style={`width:${t.gpu_fan_pct}%`}></div>
          </div>
        </div>
      </div>
      <p class="muted meta-line">
        Aktif Fan Modu:
        <strong>
          {activeProfile.fan_mode === "auto"
            ? "Otomatik"
            : activeProfile.fan_mode === "max"
              ? "Maksimum"
              : "Özel Eğri"}
        </strong>
        · Ekran: <span class="mono">{t.active_refresh_hz} Hz</span>
      </p>
    </div>

    <div class="card telemetry-card">
      <div class="telemetry-row">
        <div>
          <h3 class="card-title">Pil & Güç Tüketimi</h3>
          <div class="dgpu-heading">
            <span class="metric-value">%{Math.round(t.battery_pct)}</span>
            <span class={["badge", t.on_ac_power ? "good" : "warn"]}>
              {t.on_ac_power ? "Şarjda (AC)" : "Pilde"}
            </span>
          </div>
          <p class="muted meta-line">
            Anlık Çekim:
            <strong class="mono">
              {t.on_ac_power ? "0.0 W (AC)" : `${t.battery_power_w.toFixed(1)} W`}
            </strong>
            · {etaText}
          </p>
        </div>
        <RingGauge value={t.battery_pct} max={100} label="Pil" unit="%" tone={batteryTone} />
      </div>
      <div class="progress-track">
        <div class={`progress-fill ${batteryTone}`} style={`width:${t.battery_pct}%`}></div>
      </div>
    </div>
  </section>
</div>

<style>
  .stack {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .chord-card {
    text-align: left;
    background: var(--bg-card);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-lg);
    padding: 15px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    transition: border-color 140ms ease, background-color 140ms ease;
    box-shadow: var(--shadow-card);
  }

  .chord-card:hover {
    border-color: var(--accent);
  }

  .chord-card.selected {
    border-color: var(--accent);
    background: linear-gradient(180deg, var(--accent-soft), var(--bg-card) 68%);
  }

  .chord-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }

  .chord-name {
    font-size: 15px;
    font-weight: 700;
  }

  .chord-sub {
    margin: 0;
    font-size: 12px;
    color: var(--text-muted);
  }

  .chord-specs {
    display: flex;
    gap: 8px;
    font-size: 11px;
    color: var(--text-muted);
    margin-top: auto;
  }

  .chord-specs span {
    background: var(--bg-elevated);
    padding: 2px 6px;
    border-radius: 4px;
    border: 1px solid var(--border-subtle);
  }

  .warnings-stack {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .alert-text {
    flex: 1;
  }

  .telemetry-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .telemetry-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
  }

  .dgpu-heading {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
  }

  .meta-line {
    margin: 4px 0 0;
    font-size: 12.5px;
  }

  .fan-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 14px;
  }

  .fan-box {
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .fan-label {
    display: flex;
    justify-content: space-between;
    font-size: 12px;
    font-weight: 600;
  }

  .unit {
    font-size: 13px;
    font-weight: 500;
    color: var(--text-muted);
  }
</style>
