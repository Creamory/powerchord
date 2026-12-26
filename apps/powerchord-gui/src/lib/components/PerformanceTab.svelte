<script lang="ts">
  import { api } from "../api";
  import type { ChordProfile, CpuEpp } from "../types";
  import {
    profiles,
    priorities,
    gpuName,
    type SettingsProps,
  } from "../display";
  import ToggleSwitch from "./ToggleSwitch.svelte";
  import Segments from "./Segments.svelte";
  import RangeSlider from "./RangeSlider.svelte";
  import Icon from "./Icon.svelte";
  import Cooling from "./Cooling.svelte";
  let { snapshot, locked, write }: SettingsProps = $props();
  const p = $derived(snapshot.config.profiles[snapshot.active_chord]),
    c = $derived(snapshot.capabilities),
    d = $derived(snapshot.device);
  const patch = (fields: Partial<ChordProfile>) =>
    write(() => api.updateChordProfile({ ...p, ...fields }));

  let brightness = $state(70);
  $effect(() => {
    if (p.brightness_pct !== null) brightness = p.brightness_pct;
  });
</script>

<div class="performance">
  {#if c.has_independent_fans || c.has_custom_fan_curve}
    <Cooling {snapshot} {locked} {write} />
  {:else}
    <h1>{profiles[p.id]} profili</h1>
  {/if}
  {#if c.has_dgpu && c.has_dgpu_tgp_control}
    <section class="power">
      <RangeSlider
        watts
        label={gpuName(d.dgpu_model) + " güç sınırı (TGP)"}
        min={45}
        max={140}
        value={p.dgpu_tgp_limit_w}
        disabled={locked}
        onchange={(v) => write(() => api.setDgpuTgpLimit(v))}
      />
    </section>
  {/if}

  <div class="pair settings">
    <section class="box">
      <h2><Icon name="cpu" />İşlemci ve güç</h2>
      <label class="row">
        Güç önceliği
        <select
          disabled={locked}
          value={p.cpu_epp}
          onchange={(e) => patch({ cpu_epp: e.currentTarget.value as CpuEpp })}
        >
          {#each Object.entries(priorities) as [value, name]}<option {value}>
              {name}
            </option>{/each}
        </select>
      </label>
      <ToggleSwitch
        label="CPU Turbo Boost"
        checked={p.cpu_boost}
        disabled={locked}
        onchange={(cpu_boost) => patch({ cpu_boost })}
      />
      <ToggleSwitch
        label="Derin donanım tasarrufu"
        checked={p.deep_power_save}
        disabled={locked}
        onchange={(deep_power_save) => patch({ deep_power_save })}
      />
    </section>
    <section class="box">
      <h2><Icon name="display" />Dahili ekran</h2>
      {#if c.has_display_hz_control}
        <div class="row">
          Yenileme hızı
          <Segments
            label="Yenileme hızı"
            options={{ "60": "60 Hz", "165": "165 Hz" }}
            value={String(p.display_refresh_hz)}
            disabled={locked}
            onchange={(v) => patch({ display_refresh_hz: Number(v) })}
          />
        </div>
      {/if}
      <ToggleSwitch
        label="Geçişte parlaklığı ayarla"
        checked={p.brightness_pct !== null}
        disabled={locked}
        onchange={(v) => patch({ brightness_pct: v ? brightness : null })}
      />
      {#if p.brightness_pct !== null}
        <RangeSlider
          label="Ekran parlaklığı"
          min={5}
          max={100}
          value={p.brightness_pct}
          disabled={locked}
          onchange={(brightness_pct) => patch({ brightness_pct })}
        />
      {/if}
    </section>
  </div>
</div>

<style>
  .performance {
    display: grid;
    gap: 12px;
  }
  .power {
    border-block: 1px solid var(--line);
    padding: 14px 0 10px;
  }
  .settings .box {
    padding-top: 4px;
  }
  .settings h2 {
    font-size: 15px;
    color: var(--text);
  }
  .settings h2:after {
    display: none;
  }
  .settings :global(.row) {
    padding-block: 9px;
    min-height: 46px;
  }
  select {
    font: inherit;
    font-size: 13px;
    color: var(--text);
    appearance: none;
    background:
      linear-gradient(45deg, transparent 50%, var(--muted) 50%) right 14px
        center/5px 5px no-repeat,
      linear-gradient(135deg, var(--muted) 50%, transparent 50%) right 9px
        center/5px 5px no-repeat,
      var(--surface);
    border: 1px solid var(--line);
    border-radius: 4px;
    padding: 7px 30px 7px 10px;
    cursor: pointer;
  }
  h2 {
    margin-bottom: 4px;
  }
  .row {
    min-height: 48px;
    flex-wrap: wrap;
  }
  @media (max-width: 960px) {
    .pair {
      grid-template-columns: 1fr;
    }
  }
</style>
