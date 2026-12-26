<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "./lib/api";
  import type {
    AutomationConfig,
    ChordId,
    ChordProfile,
    FanCurve,
    FanMode,
    GuiStateResponse,
    KeyboardConfig,
    MockWorkload,
    SystemSnapshot,
    ThemeId,
    UsbOffCharging,
  } from "./lib/types";
  import OverviewTab from "./lib/components/OverviewTab.svelte";
  import PerformanceTab from "./lib/components/PerformanceTab.svelte";
  import BatteryGpuTab from "./lib/components/BatteryGpuTab.svelte";
  import DeviceKeyboardTab from "./lib/components/DeviceKeyboardTab.svelte";

  type TabId = "overview" | "performance" | "battery-gpu" | "device";

  const tabs: { id: TabId; label: string }[] = [
    { id: "overview", label: "Özet" },
    { id: "performance", label: "Performans & Fan" },
    { id: "battery-gpu", label: "Pil & GPU Bekçisi" },
    { id: "device", label: "Cihaz & Klavye" },
  ];

  let activeTab = $state<TabId>("overview");
  let snapshot = $state<SystemSnapshot | null>(null);
  let connection = $state<"daemon" | "embedded">("embedded");
  let errorMsg = $state<string | null>(null);

  function applyResponse(res: GuiStateResponse) {
    snapshot = res.snapshot;
    connection = res.connection;
    errorMsg = null;
    document.documentElement.dataset.theme = res.snapshot.config.theme;
  }

  async function runAction(promise: Promise<GuiStateResponse>) {
    try {
      const res = await promise;
      applyResponse(res);
    } catch (err) {
      errorMsg = String(err);
    }
  }

  function handleTabKeydown(ev: KeyboardEvent, idx: number) {
    let nextIdx: number | null = null;
    if (ev.key === "ArrowRight") nextIdx = (idx + 1) % tabs.length;
    else if (ev.key === "ArrowLeft") nextIdx = (idx - 1 + tabs.length) % tabs.length;
    else if (ev.key === "Home") nextIdx = 0;
    else if (ev.key === "End") nextIdx = tabs.length - 1;

    if (nextIdx !== null) {
      ev.preventDefault();
      activeTab = tabs[nextIdx].id;
      document.getElementById(`tab-${tabs[nextIdx].id}`)?.focus();
    }
  }

  onMount(() => {
    void runAction(api.getState());
    const timer = window.setInterval(() => {
      void api
        .getState()
        .then(applyResponse)
        .catch(() => {});
    }, 1000);
    return () => window.clearInterval(timer);
  });

  const handleSelectChord = (chord: ChordId) => runAction(api.setChord(chord));
  const handleSetFanMode = (mode: FanMode) => runAction(api.setFanMode(mode));
  const handleSetTgp = (watts: number) => runAction(api.setDgpuTgpLimit(watts));
  const handleUpdateProfile = (profile: ChordProfile) =>
    runAction(api.updateChordProfile(profile));
  const handleSetFanCurves = (cpu: FanCurve, gpu: FanCurve) => {
    if (!snapshot) return;
    void runAction(api.setFanCurves(snapshot.active_chord, cpu, gpu));
  };
  const handleSetBatteryLimit = (enabled: boolean) =>
    runAction(api.setBatteryChargeLimit80(enabled));
  const handleSetAutomation = (automation: AutomationConfig) =>
    runAction(api.setAutomation(automation));
  const handleReleaseProcess = (pid: number) =>
    runAction(api.releaseDgpuProcess(pid));
  const handleSetSimHdmi = (connected: boolean) =>
    runAction(api.setSimHdmi(connected));
  const handleSetSimDiscord = (enabled: boolean) =>
    runAction(api.setSimDiscordHog(enabled));
  const handleSetSimAc = (onAc: boolean) => runAction(api.setSimAcPower(onAc));
  const handleSetSimWorkload = (workload: MockWorkload) =>
    runAction(api.setSimWorkload(workload));
  const handleSetKeyboard = (keyboard: KeyboardConfig) =>
    runAction(api.setKeyboard(keyboard));
  const handleSetUsbOffCharging = (mode: UsbOffCharging) =>
    runAction(api.setUsbOffCharging(mode));
  const handleSetLcdOverdrive = (enabled: boolean) =>
    runAction(api.setLcdOverdrive(enabled));
  const handleSetBootSound = (enabled: boolean) =>
    runAction(api.setBootSound(enabled));
  const handleSetTheme = (theme: ThemeId) => runAction(api.setTheme(theme));
</script>

<div class="shell">
  <header class="topbar">
    <div class="brand">
      <div class="brand-mark" aria-hidden="true">
        <span></span><span></span><span></span>
      </div>
      <div>
        <h1>PowerChord</h1>
        <p class="device-line">
          {snapshot ? `${snapshot.device.vendor} ${snapshot.device.model}` : "Başlatılıyor…"}
        </p>
      </div>
    </div>

    <div class="topbar-meta">
      <span class={["badge", connection === "daemon" ? "good" : "accent"]}>
        {#if connection === "daemon" && snapshot}
          {#if snapshot.is_mock}
            Servis Bağlı (Simülasyon)
          {:else if snapshot.read_only}
            Servis Bağlı (Salt-Okunur)
          {:else}
            Servis Bağlı (Aktif)
          {/if}
        {:else}
          Gömülü Simülasyon
        {/if}
      </span>
      {#if snapshot}
        <span class="badge mono">
          {snapshot.telemetry.on_ac_power ? "AC" : "Pil"} · %{Math.round(snapshot.telemetry.battery_pct)}
        </span>
      {/if}
    </div>
  </header>

  <div class="tablist" role="tablist" aria-label="PowerChord kontrol sekmeleri">
    {#each tabs as tab, idx}
      <button
        type="button"
        role="tab"
        id={`tab-${tab.id}`}
        aria-selected={activeTab === tab.id}
        tabindex={activeTab === tab.id ? 0 : -1}
        onclick={() => (activeTab = tab.id)}
        onkeydown={(ev) => handleTabKeydown(ev, idx)}
      >
        {tab.label}
      </button>
    {/each}
  </div>

  {#if errorMsg}
    <div class="alert-box danger" role="alert">
      <strong>Hata:</strong> {errorMsg}
    </div>
  {/if}

  <main class="content">
    {#if !snapshot}
      <div class="card loading">Simülatör durumu yükleniyor…</div>
    {:else}
      <div
        role="tabpanel"
        aria-labelledby="tab-overview"
        hidden={activeTab !== "overview"}
      >
        <div class="panel-inner">
          <OverviewTab
            {snapshot}
            onSelectChord={handleSelectChord}
            onOpenBatteryTab={() => (activeTab = "battery-gpu")}
          />
        </div>
      </div>

      <div
        role="tabpanel"
        aria-labelledby="tab-performance"
        hidden={activeTab !== "performance"}
      >
        <div class="panel-inner">
          <PerformanceTab
            {snapshot}
            onUpdateProfile={handleUpdateProfile}
            onSetFanMode={handleSetFanMode}
            onSetTgp={handleSetTgp}
            onSetFanCurves={handleSetFanCurves}
          />
        </div>
      </div>

      <div
        role="tabpanel"
        aria-labelledby="tab-battery-gpu"
        hidden={activeTab !== "battery-gpu"}
      >
        <div class="panel-inner">
          <BatteryGpuTab
            {snapshot}
            onSetBatteryLimit={handleSetBatteryLimit}
            onSetAutomation={handleSetAutomation}
            onReleaseProcess={handleReleaseProcess}
            onSetSimHdmi={handleSetSimHdmi}
            onSetSimDiscord={handleSetSimDiscord}
            onSetSimAc={handleSetSimAc}
            onSetSimWorkload={handleSetSimWorkload}
          />
        </div>
      </div>

      <div
        role="tabpanel"
        aria-labelledby="tab-device"
        hidden={activeTab !== "device"}
      >
        <div class="panel-inner">
          <DeviceKeyboardTab
            {snapshot}
            onSetKeyboard={handleSetKeyboard}
            onSetUsbOffCharging={handleSetUsbOffCharging}
            onSetLcdOverdrive={handleSetLcdOverdrive}
            onSetBootSound={handleSetBootSound}
            onSetTheme={handleSetTheme}
          />
        </div>
      </div>
    {/if}
  </main>
</div>

<style>
  .shell {
    max-width: 1200px;
    margin: 0 auto;
    padding: 18px 22px 28px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .topbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .brand-mark {
    width: 34px;
    height: 34px;
    border-radius: 9px;
    background: var(--bg-card);
    border: 1px solid var(--border-subtle);
    display: flex;
    align-items: flex-end;
    justify-content: center;
    gap: 3px;
    padding: 7px 6px;
  }

  .brand-mark span {
    width: 4px;
    border-radius: 2px;
    background: var(--accent);
  }
  .brand-mark span:nth-child(1) {
    height: 11px;
  }
  .brand-mark span:nth-child(2) {
    height: 18px;
  }
  .brand-mark span:nth-child(3) {
    height: 8px;
  }

  h1 {
    margin: 0;
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
    line-height: 1.2;
  }

  .device-line {
    margin: 0;
    font-size: 12px;
    color: var(--text-muted);
  }

  .topbar-meta {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .tablist {
    display: flex;
    gap: 4px;
    overflow-x: auto;
    border-bottom: 1px solid var(--border-subtle);
    padding-bottom: 0;
  }

  .tablist [role="tab"] {
    position: relative;
    flex: none;
    background: transparent;
    border: none;
    padding: 10px 16px 12px;
    font-size: 13.5px;
    font-weight: 600;
    color: var(--text-muted);
    white-space: nowrap;
  }

  .tablist [role="tab"]:hover {
    color: var(--text-primary);
  }

  .tablist [role="tab"][aria-selected="true"] {
    color: var(--accent);
  }

  /* Border-based active tab indicator (visible in Forced Colors Mode). */
  .tablist [role="tab"][aria-selected="true"]::after {
    content: "";
    position: absolute;
    inset: auto 0 0;
    border-block-end: 3px solid var(--accent);
  }

  .content {
    display: flex;
    flex-direction: column;
  }

  .panel-inner {
    padding-top: 2px;
  }

  .loading {
    color: var(--text-muted);
    text-align: center;
    padding: 36px;
  }
</style>
