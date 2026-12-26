<script lang="ts">
  import { onMount } from "svelte";
  let {
    rpm,
    size = 56,
  }: { rpm: number; pct: number; size?: number } = $props();

  let wheel: SVGGElement;
  let animation: Animation | undefined = $state.raw();
  onMount(() => {
    const motion = matchMedia("(prefers-reduced-motion: reduce)");
    const spin = wheel.animate(
      [{ transform: "rotate(0deg)" }, { transform: "rotate(360deg)" }],
      { duration: 2200, iterations: Infinity },
    );
    animation = spin;
    let visible = true;
    const viewport = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      sync();
    });
    viewport.observe(wheel.ownerSVGElement!);
    function sync() {
      if (motion.matches || document.hidden || !visible) spin.pause();
      else spin.play();
    }
    sync();
    document.addEventListener("visibilitychange", sync);
    motion.addEventListener("change", sync);
    return () => {
      viewport.disconnect();
      document.removeEventListener("visibilitychange", sync);
      motion.removeEventListener("change", sync);
      spin.cancel();
    };
  });
  // Slow the visual rotation to avoid aliasing. Rate changes preserve the blade angle.
  $effect(() => {
    if (animation) animation.playbackRate = Math.max(0, rpm) / 3200;
  });
</script>

<svg
  class="rotor"
  width={size}
  height={size}
  viewBox="0 0 100 100"
  aria-hidden="true"
>
  <g class="wheel" bind:this={wheel} fill="currentColor">
    {#each Array(7) as _, i}
      <path
        transform={"rotate(" + (i * 360) / 7 + " 50 50)"}
        d="M42 40Q28 19 45 6Q51 2 64 5Q69 6 65 11Q53 23 51 37Z"
      />
    {/each}
    <circle
      cx="50"
      cy="50"
      r="8"
      fill="none"
      stroke="currentColor"
      stroke-width="5"
    />
  </g>
</svg>

<style>
  .rotor {
    color: var(--tone, var(--accent));
    opacity: 0.92;
  }
  .wheel {
    transform-origin: 50px 50px;
  }
</style>
