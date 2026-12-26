<script lang="ts" generics="T extends string">
  let {
    label,
    value,
    options,
    disabled,
    onchange,
  }: {
    label: string;
    value: T;
    options: Record<T, string>;
    disabled: boolean;
    onchange: (v: T) => void;
  } = $props();
</script>

<div class="segments" role="group" aria-label={label}>
  {#each Object.keys(options) as key}
    <button
      {disabled}
      aria-pressed={value === key}
      onclick={() => onchange(key as T)}
    >
      {options[key as T]}
    </button>
  {/each}
</div>
