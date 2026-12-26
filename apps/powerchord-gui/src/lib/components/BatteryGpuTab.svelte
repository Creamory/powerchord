<script lang="ts">
  import type { AutomationConfig, MockWorkload, SystemSnapshot } from "../types";

  interface Props {
    snapshot: SystemSnapshot;
    onSetBatteryLimit: (enabled: boolean) => void;
    onSetAutomation: (automation: AutomationConfig) => void;
    onReleaseProcess: (pid: number) => void;
    onSetSimHdmi: (connected: boolean) => void;
    onSetSimDiscord: (enabled: boolean) => void;
    onSetSimAc: (onAc: boolean) => void;
    onSetSimWorkload: (workload: MockWorkload) => void;
  }

  let {
    snapshot,
    onSetBatteryLimit,
    onSetAutomation,
    onReleaseProcess,
    onSetSimHdmi,
    onSetSimDiscord,
    onSetSimAc,
    onSetSimWorkload,
  }: Props = $props();

  const t = $derived(snapshot.telemetry);
  const auto = $derived(snapshot.config.automation);
  const sim = $derived(snapshot.sim);
  const connectedOutputNames = $derived.by(() => {
    const matches = t.dgpu_wake_reasons
      .map((r) => r.split(" ")[0])
      .filter((name) => snapshot.capabilities.dgpu_wired_outputs.includes(name));
    if (matches.length > 0) return Array.from(new Set(matches)).join(", ");
    if (snapshot.capabilities.dgpu_wired_outputs.length > 0) {
      return snapshot.capabilities.dgpu_wired_outputs.join(", ");
    }
    return "Harici Ekran";
  });

  function patchAuto(partial: Partial<AutomationConfig>) {
    onSetAutomation({ ...auto, ...partial });
  }
</script>

<div class="stack">
  <div class="grid-2">
    <section class="card">
      <h3 class="card-title">Pil Koruma & Otomasyon</h3>
      <div class="switch-list">
        <label class="switch-row">
          <div>
            <strong>%80 Pil Koruma Sınırı</strong>
            <div class="muted small">
              {#if snapshot.capabilities.has_battery_charge_limit}
                Sürekli prizde kullanımda pil hücre ömrünü uzatmak için şarjı %80'de durdurur.
              {:else}
                Bu özellik Faz 3 Acer WMI sürücüsüyle veya desteklenen donanımda aktifleşir.
              {/if}
            </div>
          </div>
          <input
            type="checkbox"
            disabled={!snapshot.capabilities.has_battery_charge_limit}
            checked={snapshot.config.battery_charge_limit_80}
            onchange={(ev) =>
              onSetBatteryLimit((ev.currentTarget as HTMLInputElement).checked)}
          />
        </label>

        <label class="switch-row">
          <div>
            <strong>Şarjdan çekince otomatik Düşük mod</strong>
            <div class="muted small">AC adaptörü çıkarıldığında otomatik olarak Düşük / Pil moduna geçer.</div>
          </div>
          <input
            type="checkbox"
            checked={auto.auto_low_on_battery}
            onchange={(ev) =>
              patchAuto({
                auto_low_on_battery: (ev.currentTarget as HTMLInputElement).checked,
              })}
          />
        </label>

        <label class="switch-row">
          <div>
            <strong>Oyun algılandığında otomatik Maksimum mod</strong>
            <div class="muted small">Tam ekran Vulkan/3D yükünde RTX 4060'ı 140W profiline alır.</div>
          </div>
          <input
            type="checkbox"
            checked={auto.auto_max_on_gaming}
            onchange={(ev) =>
              patchAuto({
                auto_max_on_gaming: (ev.currentTarget as HTMLInputElement).checked,
              })}
          />
        </label>

        <label class="switch-row">
          <div>
            <strong>Yerel LLM algılandığında otomatik LLM modu</strong>
            <div class="muted small">Ollama / llama.cpp tespit edildiğinde 90W verimli profile geçer.</div>
          </div>
          <input
            type="checkbox"
            checked={auto.auto_max_llm_on_llm}
            onchange={(ev) =>
              patchAuto({
                auto_max_llm_on_llm: (ev.currentTarget as HTMLInputElement).checked,
              })}
          />
        </label>
      </div>
    </section>

    <section class="card status-card">
      <div>
        <h3 class="card-title">RTX 4060 Uyku Durumu (RTD3 Bekçisi)</h3>
        <div class="status-head">
          <span
            class={["badge", t.dgpu_power_state === "d3-cold" ? "good" : "warn"]}
          >
            {t.dgpu_power_state === "d3-cold"
              ? "0W D3cold Uykuda"
              : `Uyanık D0 (${t.dgpu_power_w.toFixed(1)}W)`}
          </span>
          <span class="muted small mono">
            Çekim: {t.on_ac_power ? "AC" : `${t.battery_power_w.toFixed(1)}W`}
          </span>
        </div>

        {#if sim.hdmi_connected}
          <div class="alert-box danger" role="alert">
            <div>
              <strong>{connectedOutputNames} Fiziksel Bağlantı Engeli:</strong> Bu çıkış doğrudan
              harici ekran kartına bağlı olduğu için Düşük modda bile dGPU D3cold uykusuna geçemez.
            </div>
          </div>
        {:else if t.dgpu_power_state === "d3-cold"}
          <div class="alert-box good" role="status">
            <div>
              <strong>Temiz Uyku Aktif:</strong> RTX 4060 şu anda 0.0W çekiyor ve hiçbir harici
              süreç tarafından kilitlenmiyor.
            </div>
          </div>
        {/if}

        {#if t.dgpu_wake_reasons.length > 0}
          <ul class="reason-list">
            {#each t.dgpu_wake_reasons as reason}
              <li>{reason}</li>
            {/each}
          </ul>
        {/if}
      </div>
    </section>
  </div>

  <section class="card">
    <h3 class="card-title">dGPU Süreç Bekçisi</h3>
    <h2 class="heading" id="dgpu-proc-caption">RTX 4060'ı Uyanık Tutan Uygulamalar</h2>

    {#if t.dgpu_processes.length === 0}
      <p class="muted empty-state">
        Şu anda RTX 4060 üzerinde VRAM veya GPU bağlamı tutan bir uygulama yok.
      </p>
    {:else}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div
        class="table-wrapper"
        role="region"
        tabindex="0"
        aria-labelledby="dgpu-proc-caption"
      >
        <table class="proc-table">
          <thead>
            <tr>
              <th scope="col">Süreç</th>
              <th scope="col">PID</th>
              <th scope="col">VRAM</th>
              <th scope="col">Neden</th>
              <th scope="col">İşlem</th>
            </tr>
          </thead>
          <tbody>
            {#each t.dgpu_processes as proc}
              <tr>
                <th scope="row" class="mono">{proc.name}</th>
                <td class="mono">{proc.pid}</td>
                <td class="mono">{proc.vram_mb} MB</td>
                <td class="muted">{proc.note}</td>
                <td>
                  {#if proc.releasable}
                    <button
                      type="button"
                      class="btn btn-primary btn-sm"
                      disabled={snapshot.read_only}
                      onclick={() => onReleaseProcess(proc.pid)}
                    >
                      Uyut / Serbest Bırak
                    </button>
                  {:else}
                    <span class="badge">Sistem / Korunan</span>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>

  {#if snapshot.is_mock}
    <section class="card sim-card">
      <div class="sim-header">
        <div>
          <h3 class="card-title">Faz 1 Test Paneli</h3>
          <h2 class="heading">Simülasyon Test Senaryoları</h2>
        </div>
        <span class="badge">MockNitro16Backend</span>
      </div>

      <div class="sim-grid">
        <div class="sim-control">
          <span class="muted small">HDMI-A-2 Bağlantısı</span>
          <button
            type="button"
            class={sim.hdmi_connected ? "btn btn-primary" : "btn"}
            aria-pressed={sim.hdmi_connected}
            onclick={() => onSetSimHdmi(!sim.hdmi_connected)}
          >
            {sim.hdmi_connected ? "HDMI Takılı (Çıkar)" : "HDMI Çıkarıldı (Tak)"}
          </button>
        </div>

        <div class="sim-control">
          <span class="muted small">Discord GPU Süreci (PID 1939)</span>
          <button
            type="button"
            class={sim.discord_gpu_hog ? "btn btn-primary" : "btn"}
            aria-pressed={sim.discord_gpu_hog}
            onclick={() => onSetSimDiscord(!sim.discord_gpu_hog)}
          >
            {sim.discord_gpu_hog ? "Discord Açık (Kapat)" : "Discord Kapalı (Aç)"}
          </button>
        </div>

        <div class="sim-control">
          <span class="muted small">Güç Kaynağı</span>
          <button
            type="button"
            class={sim.on_ac_power ? "btn" : "btn btn-primary"}
            aria-pressed={!sim.on_ac_power}
            onclick={() => onSetSimAc(!sim.on_ac_power)}
          >
            {sim.on_ac_power ? "Şarjda (Pile Geç)" : "Pilde (Şarja Tak)"}
          </button>
        </div>

        <label class="sim-control">
          <span class="muted small">Simüle Edilen İş Yükü</span>
          <select
            value={sim.workload}
            onchange={(ev) =>
              onSetSimWorkload((ev.currentTarget as HTMLSelectElement).value as MockWorkload)}
          >
            <option value="idle">Boşta (Idle)</option>
            <option value="moderate">Orta Yük (Moderate)</option>
            <option value="gaming">Oyun (Gaming)</option>
            <option value="local-llm">Yerel LLM (Ollama/llama.cpp)</option>
          </select>
        </label>
      </div>
    </section>
  {/if}
</div>

<style>
  .stack {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .heading {
    margin: 0 0 12px;
    font-size: 17px;
    font-weight: 700;
  }

  .small {
    font-size: 12px;
  }

  .switch-list {
    margin-top: 8px;
  }

  .status-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .status-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin: 10px 0 12px;
  }

  .reason-list {
    margin: 12px 0 0;
    padding-left: 18px;
    color: var(--text-muted);
    font-size: 13px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .empty-state {
    margin: 6px 0 0;
  }

  .table-wrapper {
    overflow: auto;
    max-inline-size: 100%;
    container-type: inline-size;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
  }

  .proc-table {
    width: 100%;
    border-collapse: separate;
    border-spacing: 0;
    font-size: 13px;
    --label-2: "PID";
    --label-3: "VRAM";
    --label-4: "Neden";
    --label-5: "İşlem";
  }

  .proc-table thead {
    position: sticky;
    inset-block-start: 0;
    z-index: 1;
    background: var(--bg-elevated);
  }

  .proc-table th,
  .proc-table td {
    text-align: left;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border-subtle);
    white-space: nowrap;
  }

  .proc-table tbody tr:last-child th,
  .proc-table tbody tr:last-child td {
    border-bottom: none;
  }

  .proc-table tbody th {
    position: sticky;
    inset-inline-start: 0;
    background: var(--bg-card);
    font-weight: 600;
  }

  @container (width < 560px) {
    .proc-table,
    .proc-table thead,
    .proc-table tbody,
    .proc-table tr,
    .proc-table th,
    .proc-table td {
      display: block;
    }

    .proc-table thead {
      display: none;
    }

    .proc-table tr {
      border-bottom: 1px solid var(--border-subtle);
      padding: 8px 0;
    }

    .proc-table th,
    .proc-table td {
      border-bottom: none;
      padding: 4px 12px;
      white-space: normal;
    }

    .proc-table td:nth-child(2)::before {
      content: var(--label-2) ": ";
      color: var(--text-muted);
    }
    .proc-table td:nth-child(3)::before {
      content: var(--label-3) ": ";
      color: var(--text-muted);
    }
    .proc-table td:nth-child(4)::before {
      content: var(--label-4) ": ";
      color: var(--text-muted);
    }
    .proc-table td:nth-child(5)::before {
      content: var(--label-5) ": ";
      color: var(--text-muted);
    }
  }

  .sim-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 12px;
  }

  .sim-header .heading {
    margin: 0;
  }

  .sim-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
    gap: 12px;
  }

  .sim-control {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .sim-control select {
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    padding: 8px 10px;
  }
</style>
