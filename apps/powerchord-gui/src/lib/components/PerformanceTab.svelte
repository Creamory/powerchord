<script lang="ts">
  import {
    CHORD_META,
    type ChordProfile,
    type CpuEpp,
    type FanCurve,
    type FanMode,
    type SystemSnapshot,
  } from "../types";
  import FanCurveEditor from "./FanCurveEditor.svelte";

  interface Props {
    snapshot: SystemSnapshot;
    onUpdateProfile: (profile: ChordProfile) => void;
    onSetFanMode: (mode: FanMode) => void;
    onSetTgp: (watts: number) => void;
    onSetFanCurves: (cpu: FanCurve, gpu: FanCurve) => void;
  }

  let {
    snapshot,
    onUpdateProfile,
    onSetFanMode,
    onSetTgp,
    onSetFanCurves,
  }: Props = $props();

  const profile = $derived(snapshot.config.profiles[snapshot.active_chord]);
  const meta = $derived(CHORD_META[snapshot.active_chord]);
  const caps = $derived(snapshot.capabilities);

  let pendingTgp = $state(90);
  let isAdjustingTgp = $state(false);
  $effect(() => {
    const incoming = profile.dgpu_tgp_limit_w;
    if (!isAdjustingTgp) {
      pendingTgp = incoming;
    }
  });

  let pendingBrightness = $state(70);
  let isAdjustingBrightness = $state(false);
  $effect(() => {
    const incoming = profile.brightness_pct;
    if (!isAdjustingBrightness && incoming !== null) {
      pendingBrightness = incoming;
    }
  });

  function patchProfile(partial: Partial<ChordProfile>) {
    onUpdateProfile({ ...profile, ...partial });
  }

  const eppOptions: { value: CpuEpp; label: string }[] = [
    { value: "power", label: "power (Pil)" },
    { value: "balance_power", label: "balance_power (Dengeli Pil)" },
    { value: "balance_performance", label: "balance_performance (Dengeli Hız)" },
    { value: "performance", label: "performance (Maksimum)" },
  ];
</script>

<div class="stack">
  <div class="grid-2">
    <section class="card">
      <div class="section-head">
        <div>
          <h3 class="card-title">Aktif Mod Kuralları</h3>
          <h2 class="heading">{meta.title}</h2>
        </div>
        <span class="badge accent mono">{snapshot.active_chord}</span>
      </div>

      <div class="form-grid">
        <label class="field">
          <span>CPU EPP Profili</span>
          <select
            value={profile.cpu_epp}
            onchange={(ev) =>
              patchProfile({
                cpu_epp: (ev.currentTarget as HTMLSelectElement).value as CpuEpp,
              })}
          >
            {#each eppOptions as opt}
              <option value={opt.value}>{opt.label}</option>
            {/each}
          </select>
        </label>

        <div class="field">
          <span>Ekran Yenileme Hızı Hedefi</span>
          <div class="segmented" role="group" aria-label="Ekran yenileme hızı">
            <button
              type="button"
              aria-pressed={profile.display_refresh_hz === 60}
              onclick={() => patchProfile({ display_refresh_hz: 60 })}
            >
              60 Hz
            </button>
            <button
              type="button"
              aria-pressed={profile.display_refresh_hz === 165}
              onclick={() => patchProfile({ display_refresh_hz: 165 })}
            >
              165 Hz
            </button>
          </div>
        </div>
      </div>

      <div class="switches">
        <label class="switch-row">
          <div>
            <strong>CPU Turbo Boost</strong>
            <div class="muted small">
              Yerel LLM modunda ortak soğutma borusunu serin tutmak için kapalı önerilir.
            </div>
          </div>
          <input
            type="checkbox"
            checked={profile.cpu_boost}
            onchange={(ev) =>
              patchProfile({ cpu_boost: (ev.currentTarget as HTMLInputElement).checked })}
          />
        </label>

        <label class="switch-row">
          <div>
            <strong>Derin Donanım Güç Tasarrufu</strong>
            <div class="muted small">
              Wi-Fi (`iw`), PCIe ASPM ve ses güç yönetimini agresif tasarruf moduna alır.
            </div>
          </div>
          <input
            type="checkbox"
            checked={profile.deep_power_save}
            onchange={(ev) =>
              patchProfile({
                deep_power_save: (ev.currentTarget as HTMLInputElement).checked,
              })}
          />
        </label>

        <div class="brightness-block">
          <label class="switch-row">
            <div>
              <strong>Mod geçişinde parlaklığı ayarla</strong>
              <div class="muted small">
                Kapalıyken ekran parlaklığına dokunulmaz (`amdgpu_bl1`).
              </div>
            </div>
            <input
              type="checkbox"
              checked={profile.brightness_pct !== null}
              onchange={(ev) =>
                patchProfile({
                  brightness_pct: (ev.currentTarget as HTMLInputElement).checked
                    ? pendingBrightness
                    : null,
                })}
            />
          </label>
          {#if profile.brightness_pct !== null}
            <div class="brightness-slider">
              <span class="mono small muted">%{pendingBrightness}</span>
              <input
                type="range"
                min="5"
                max="100"
                step="5"
                aria-label="Mod ekran parlaklık yüzdesi"
                value={pendingBrightness}
                onpointerdown={() => {
                  isAdjustingBrightness = true;
                }}
                oninput={(ev) => {
                  isAdjustingBrightness = true;
                  pendingBrightness = Number((ev.currentTarget as HTMLInputElement).value);
                }}
                onpointerup={() => {
                  isAdjustingBrightness = false;
                  patchProfile({ brightness_pct: pendingBrightness });
                }}
                onpointercancel={() => {
                  isAdjustingBrightness = false;
                }}
                onchange={() => {
                  isAdjustingBrightness = false;
                  patchProfile({ brightness_pct: pendingBrightness });
                }}
              />
            </div>
          {/if}
        </div>
      </div>
    </section>

    <section class="card tgp-card">
      <div>
        <h3 class="card-title">RTX 4060 Güç Sınırı (TGP)</h3>
        <div class="tgp-top">
          <span class="metric-value mono">{pendingTgp} W</span>
          <span class={["badge", pendingTgp <= 95 ? "good" : "accent"]}>
            {pendingTgp === 90
              ? "LLM Verimlilik Tatlı Noktası"
              : pendingTgp >= 130
                ? "Maksimum Performans"
                : pendingTgp <= 55
                  ? "Ultra Sessiz"
                  : "Dengeli Güç"}
          </span>
        </div>
        <p class="muted small">
          RTX 4060 Laptop GPU için anlık üst güç sınırı (45W – 140W). Ayarlar
          <span class="mono">config.toml</span> dosyasına kaydedilir.
        </p>
      </div>

      <div class="slider-wrap">
        <input
          type="range"
          min="45"
          max="140"
          step="5"
          disabled={!caps.has_dgpu_tgp_control}
          value={pendingTgp}
          aria-label="RTX 4060 TGP Watt sınırı"
          onpointerdown={() => {
            isAdjustingTgp = true;
          }}
          onfocus={() => {
            isAdjustingTgp = true;
          }}
          oninput={(ev) => {
            isAdjustingTgp = true;
            pendingTgp = Number((ev.currentTarget as HTMLInputElement).value);
          }}
          onpointerup={() => {
            isAdjustingTgp = false;
            onSetTgp(pendingTgp);
          }}
          onpointercancel={() => {
            isAdjustingTgp = false;
          }}
          onblur={() => {
            isAdjustingTgp = false;
          }}
          onchange={() => {
            isAdjustingTgp = false;
            onSetTgp(pendingTgp);
          }}
        />
        <div class="slider-ticks mono muted">
          <span>45W</span>
          <span>70W</span>
          <span>90W</span>
          <span>115W</span>
          <span>140W</span>
        </div>
      </div>

      <div class="preset-row">
        <button type="button" class="btn btn-sm" disabled={!caps.has_dgpu_tgp_control} onclick={() => onSetTgp(60)}>60W</button>
        <button type="button" class="btn btn-sm" disabled={!caps.has_dgpu_tgp_control} onclick={() => onSetTgp(70)}>70W</button>
        <button type="button" class="btn btn-sm" disabled={!caps.has_dgpu_tgp_control} onclick={() => onSetTgp(90)}>90W (LLM)</button>
        <button type="button" class="btn btn-sm" disabled={!caps.has_dgpu_tgp_control} onclick={() => onSetTgp(115)}>115W</button>
        <button type="button" class="btn btn-sm" disabled={!caps.has_dgpu_tgp_control} onclick={() => onSetTgp(140)}>140W (Oyun)</button>
      </div>
    </section>
  </div>

  <section class="card">
    <div class="section-head">
      <div>
        <h3 class="card-title">Soğutma & Fan Kontrolü</h3>
        <h2 class="heading">Bağımsız CPU / GPU Fan Eğrileri</h2>
      </div>
      <div class="segmented" role="group" aria-label="Fan kontrol modu">
        <button
          type="button"
          disabled={!caps.has_independent_fans}
          aria-pressed={profile.fan_mode === "auto"}
          onclick={() => onSetFanMode("auto")}
        >
          Otomatik
        </button>
        <button
          type="button"
          disabled={!caps.has_independent_fans}
          aria-pressed={profile.fan_mode === "max"}
          onclick={() => onSetFanMode("max")}
        >
          Maksimum
        </button>
        <button
          type="button"
          disabled={!caps.has_custom_fan_curve}
          aria-pressed={profile.fan_mode === "custom"}
          onclick={() => onSetFanMode("custom")}
        >
          Özel Eğri
        </button>
      </div>
    </div>

    {#if !caps.has_independent_fans || !caps.has_custom_fan_curve}
      <p class="muted small cap-note">
        Bu özellik Faz 3 Acer WMI sürücüsüyle veya desteklenen donanımda aktifleşir.
      </p>
    {/if}

    <div class="grid-2 curve-grid">
      <FanCurveEditor
        title="CPU Fan Eğrisi (Ryzen 7 7840HS)"
        curve={profile.cpu_fan_curve}
        currentTemp={snapshot.telemetry.cpu_temp_c}
        accentColor="var(--accent)"
        disabled={!caps.has_custom_fan_curve}
        onchange={(nextCpu) => onSetFanCurves(nextCpu, profile.gpu_fan_curve)}
      />
      <FanCurveEditor
        title="GPU Fan Eğrisi (RTX 4060)"
        curve={profile.gpu_fan_curve}
        currentTemp={snapshot.telemetry.gpu_temp_c}
        accentColor="var(--good)"
        disabled={!caps.has_custom_fan_curve}
        onchange={(nextGpu) => onSetFanCurves(profile.cpu_fan_curve, nextGpu)}
      />
    </div>
  </section>
</div>

<style>
  .stack {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    margin-bottom: 14px;
  }

  .heading {
    margin: 0;
    font-size: 18px;
    font-weight: 700;
  }

  .form-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
    gap: 14px;
    margin-bottom: 14px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--text-muted);
  }

  select {
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 8px 10px;
    color: var(--text-primary);
  }

  .switches {
    border-top: 1px solid var(--border-subtle);
    padding-top: 8px;
  }

  .small {
    font-size: 12px;
  }

  .tgp-card {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 16px;
  }

  .tgp-top {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    margin: 6px 0;
  }

  .slider-wrap input[type="range"] {
    width: 100%;
    cursor: pointer;
  }

  .slider-ticks {
    display: flex;
    justify-content: space-between;
    font-size: 11px;
    margin-top: 4px;
  }

  .preset-row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .curve-grid {
    margin-top: 4px;
  }

  .cap-note {
    margin: -6px 0 12px;
  }

  .brightness-block {
    border-top: 1px solid var(--border-subtle);
    padding-top: 4px;
  }

  .brightness-slider {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 4px 0 2px;
  }

  .brightness-slider input[type="range"] {
    flex: 1;
    cursor: pointer;
  }
</style>
