<script lang="ts">
  const paths = {
    overview: "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z",
    performance: "M2 13h5l3-9 4 16 3-9h5",
    battery:
      "M4 6h14q2 0 2 2v8q0 2-2 2H4q-2 0-2-2V8q0-2 2-2M23 10v4M6 10v4m4-4v4m4-4v4",
    device:
      "M2 5h20v14H2zM5 9h.3m3 0h.3m3 0h.3m3 0h.3m3 0h.3M5 12h.3m3 0h.3m3 0h.3m3 0h.3m3 0h.3M8 15h8",
    fan: "M14 12a2 2 0 1 1-4 0 2 2 0 1 1 4 0M10 11C1 6 13 0 15 3L13 10M13 10C18 1 24 13 21 15L14 13M14 13C23 18 11 24 9 21L11 14M11 14C6 23 0 11 3 9L10 11",
    cpu: "M5 5h14v14H5zM9 9h6v6H9zM8 2v3m4-3v3m4-3v3M8 19v3m4-3v3m4-3v3M2 8h3m-3 4h3m-3 4h3M19 8h3m-3 4h3m-3 4h3",
    gpu: "M2 4v16m0-14h20v11H2m5 0v2h8v-2M11 11.5a3 3 0 1 1-6 0 3 3 0 1 1 6 0m3-2h5m-5 4h5",
    display: "M2 4h20v13H2zM12 17v4m-5 0h10",
    right: "M9 6l6 6-6 6",
    low: "M4 20 16 8M6 18C0 5 14 6 20 3c0 10-2 18-14 15Z",
    medium: "M4 17a9 9 0 1 1 16 0H4Zm8-5 4-5m-5 6a1 1 0 1 0 2 0 1 1 0 1 0-2 0",
    max: "M14 2 4 14h7l-1 8 10-12h-7z",
    llm: "M12 2 22 8 12 14 2 8zM2 13l10 6 10-6M12 14v5",
  };
  let { name, size = 18 }: { name: keyof typeof paths; size?: number } =
    $props();
</script>

<svg
  aria-hidden="true"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-linecap="round"
  stroke-linejoin="round"
>
  <path vector-effect="non-scaling-stroke" stroke-width="1.5" d={paths[name]} />
</svg>
