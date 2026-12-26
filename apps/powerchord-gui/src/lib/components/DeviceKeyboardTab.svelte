<script lang="ts">
  import {
    THEME_OPTIONS,
    type KeyboardConfig,
    type RgbEffect,
    type SystemSnapshot,
    type ThemeId,
    type UsbOffCharging,
  } from "../types";

  interface Props {
    snapshot: SystemSnapshot;
    onSetKeyboard: (keyboard: KeyboardConfig) => void;
    onSetUsbOffCharging: (mode: UsbOffCharging) => void;
    onSetLcdOverdrive: (enabled: boolean) => void;
    onSetBootSound: (enabled: boolean) => void;
    onSetTheme: (theme: ThemeId) => void;
  }

  let {
    snapshot,
    onSetKeyboard,
    onSetUsbOffCharging,
    onSetLcdOverdrive,
    onSetBootSound,
    onSetTheme,
  }: Props = $props();

  const kb = $derived(snapshot.config.keyboard);
  const caps = $derived(snapshot.capabilities);
  const wmiHint = "Bu özellik Faz 3 Acer WMI sürücüsüyle veya desteklenen donanımda aktifleşir.";

  function setZoneColor(index: number, color: string) {
    const zones: [string, string, string, string] = [...kb.zones] as [
      string,
      string,
      string,
      string,
    ];
    zones[index] = color;
    onSetKeyboard({ ...kb, zones });
  }

  const usbOptions: { value: UsbOffCharging; label: string }[] = [
    { value: "off", label: "Kapalı" },
    { value: "limit10", label: "%10" },
    { value: "limit20", label: "%20" },
    { value: "limit30", label: "%30" },
  ];

  const effectOptions: { value: RgbEffect; label: string }[] = [
    { value: "static", label: "Sabit" },
    { value: "breathing", label: "Nefes" },
    { value: "wave", label: "Yumuşak Dalga" },
    { value: "off", label: "Kapalı" },
  ];
</script>

<div class="stack">
  <section class="card">
    <div class="kb-head">
      <div>
        <h3 class="card-title">4 Bölgeli Klavye Aydınlatması</h3>
        <h2 class="heading">Bölge Renkleri & Parlaklık</h2>
      </div>
      <span class="badge mono">Parlaklık %{kb.brightness}</span>
    </div>

    {#if !caps.has_four_zone_rgb}
      <div class="alert-box cap-banner" role="status">
        <div>{wmiHint}</div>
      </div>
    {/if}

    <div
      class="kb-preview"
      aria-label="4 bölgeli klavye aydınlatma önizlemesi"
      style={`opacity:${!caps.has_four_zone_rgb ? 0.35 : kb.effect === "off" ? 0.15 : Math.max(0.2, kb.brightness / 100)};`}
    >
      {#each kb.zones as color, i}
        <div class="kb-zone-preview" style={`background:${color};`}>
          <span>Bölge {i + 1}</span>
        </div>
      {/each}
    </div>

    <div class="zone-pickers">
      {#each kb.zones as color, i}
        <label class="zone-item">
          <span class="muted small">Bölge {i + 1}</span>
          <div class="color-row">
            <input
              type="color"
              disabled={!caps.has_four_zone_rgb}
              value={color}
              aria-label={`Bölge ${i + 1} rengi`}
              onchange={(ev) =>
                setZoneColor(i, (ev.currentTarget as HTMLInputElement).value)}
            />
            <span class="mono small">{color}</span>
          </div>
        </label>
      {/each}
    </div>

    <div class="controls-grid">
      <label class="field">
        <span>Parlaklık (%{kb.brightness})</span>
        <input
          type="range"
          min="0"
          max="100"
          step="5"
          disabled={!caps.has_four_zone_rgb}
          value={kb.brightness}
          onchange={(ev) =>
            onSetKeyboard({
              ...kb,
              brightness: Number((ev.currentTarget as HTMLInputElement).value),
            })}
        />
      </label>

      <label class="field">
        <span>Efekt</span>
        <select
          disabled={!caps.has_four_zone_rgb}
          value={kb.effect}
          onchange={(ev) =>
            onSetKeyboard({
              ...kb,
              effect: (ev.currentTarget as HTMLSelectElement).value as RgbEffect,
            })}
        >
          {#each effectOptions as opt}
            <option value={opt.value}>{opt.label}</option>
          {/each}
        </select>
      </label>
    </div>

    <label class="switch-row">
      <div>
        <strong>30 Saniye Arka Işık Zaman Aşımı</strong>
        <div class="muted small">
          {caps.has_four_zone_rgb
            ? "Klavye kullanılmadığında arka ışığı 30 saniye sonra söndürür."
            : wmiHint}
        </div>
      </div>
      <input
        type="checkbox"
        disabled={!caps.has_four_zone_rgb}
        checked={kb.timeout_30s}
        onchange={(ev) =>
          onSetKeyboard({
            ...kb,
            timeout_30s: (ev.currentTarget as HTMLInputElement).checked,
          })}
      />
    </label>
  </section>

  <div class="grid-2">
    <section class="card">
      <h3 class="card-title">Cihaz Seçenekleri</h3>
      <div class="device-controls">
        <div class="usb-row">
          <div>
            <strong>Kapalıyken USB Şarjı</strong>
            <div class="muted small">
              {caps.has_usb_off_charging
                ? "Pil belirtilen yüzdenin altına inince USB gücü kesilir."
                : wmiHint}
            </div>
          </div>
          <div class="segmented" role="group" aria-label="Kapalıyken USB şarj sınırı">
            {#each usbOptions as opt}
              <button
                type="button"
                disabled={!caps.has_usb_off_charging}
                aria-pressed={snapshot.config.usb_off_charging === opt.value}
                onclick={() => onSetUsbOffCharging(opt.value)}
              >
                {opt.label}
              </button>
            {/each}
          </div>
        </div>

        <label class="switch-row">
          <div>
            <strong>LCD Overdrive</strong>
            <div class="muted small">
              {caps.has_lcd_overdrive
                ? "Hızlı hareketlerde panel tepki süresini kısaltır."
                : wmiHint}
            </div>
          </div>
          <input
            type="checkbox"
            disabled={!caps.has_lcd_overdrive}
            checked={snapshot.config.lcd_overdrive}
            onchange={(ev) =>
              onSetLcdOverdrive((ev.currentTarget as HTMLInputElement).checked)}
          />
        </label>

        <label class="switch-row">
          <div>
            <strong>Açılış Sesi</strong>
            <div class="muted small">
              {caps.has_boot_sound
                ? "Bilgisayar açılışındaki Nitro başlangıç sesini açar/kapatır."
                : wmiHint}
            </div>
          </div>
          <input
            type="checkbox"
            disabled={!caps.has_boot_sound}
            checked={snapshot.config.boot_sound}
            onchange={(ev) =>
              onSetBootSound((ev.currentTarget as HTMLInputElement).checked)}
          />
        </label>
      </div>
    </section>

    <section class="card">
      <h3 class="card-title">Görünüm</h3>
      <h2 class="heading">Uygulama Teması</h2>
      <div class="theme-list">
        {#each THEME_OPTIONS as theme}
          <button
            type="button"
            class={["theme-card", snapshot.config.theme === theme.id && "selected"]}
            aria-pressed={snapshot.config.theme === theme.id}
            onclick={() => onSetTheme(theme.id)}
          >
            <div class="theme-swatch" data-swatch={theme.id}>
              <span></span><span></span><span></span>
            </div>
            <div>
              <div class="theme-name">{theme.name}</div>
              <div class="muted small">{theme.desc}</div>
            </div>
            {#if snapshot.config.theme === theme.id}
              <span class="badge accent">Aktif</span>
            {/if}
          </button>
        {/each}
      </div>
    </section>
  </div>
</div>

<style>
  .stack {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .kb-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 12px;
  }

  .heading {
    margin: 0 0 12px;
    font-size: 17px;
    font-weight: 700;
  }

  .kb-head .heading {
    margin: 0;
  }

  .cap-banner {
    margin-bottom: 12px;
  }

  .kb-preview {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 4px;
    padding: 8px;
    background: var(--bg-app);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    margin-bottom: 14px;
    transition: opacity 200ms ease;
  }

  .kb-zone-preview {
    height: 36px;
    border-radius: 5px;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 11px;
    font-weight: 700;
    color: #0b1118;
    text-shadow: 0 1px 1px rgb(255 255 255 / 0.35);
  }

  .zone-pickers {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 10px;
    margin-bottom: 14px;
  }

  @media (max-width: 720px) {
    .zone-pickers {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }

  .zone-item {
    display: flex;
    flex-direction: column;
    gap: 6px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 8px 10px;
  }

  .color-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  input[type="color"] {
    width: 28px;
    height: 28px;
    padding: 0;
    border: 1px solid var(--border-subtle);
    border-radius: 5px;
    background: transparent;
    cursor: pointer;
  }

  .controls-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 14px;
    margin-bottom: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--text-muted);
  }

  .field select {
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 8px 10px;
  }

  .device-controls {
    margin-top: 8px;
  }

  .usb-row {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-bottom: 12px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .small {
    font-size: 12px;
  }

  .theme-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .theme-card {
    display: flex;
    align-items: center;
    gap: 12px;
    text-align: left;
    padding: 10px 12px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    transition: border-color 140ms ease;
  }

  .theme-card:hover,
  .theme-card.selected {
    border-color: var(--accent);
  }

  .theme-card .badge {
    margin-left: auto;
  }

  .theme-name {
    font-weight: 600;
    font-size: 13.5px;
  }

  .theme-swatch {
    display: inline-flex;
    border-radius: 6px;
    overflow: hidden;
    border: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .theme-swatch span {
    width: 12px;
    height: 26px;
    display: block;
  }

  .theme-swatch[data-swatch="slate-dark"] span:nth-child(1) {
    background: #12161d;
  }
  .theme-swatch[data-swatch="slate-dark"] span:nth-child(2) {
    background: #1a202a;
  }
  .theme-swatch[data-swatch="slate-dark"] span:nth-child(3) {
    background: #38bdf8;
  }

  .theme-swatch[data-swatch="nitro-clean"] span:nth-child(1) {
    background: #141416;
  }
  .theme-swatch[data-swatch="nitro-clean"] span:nth-child(2) {
    background: #25252b;
  }
  .theme-swatch[data-swatch="nitro-clean"] span:nth-child(3) {
    background: #f06a4b;
  }

  .theme-swatch[data-swatch="daylight"] span:nth-child(1) {
    background: #f3f6fa;
  }
  .theme-swatch[data-swatch="daylight"] span:nth-child(2) {
    background: #ffffff;
  }
  .theme-swatch[data-swatch="daylight"] span:nth-child(3) {
    background: #0284c7;
  }
</style>
