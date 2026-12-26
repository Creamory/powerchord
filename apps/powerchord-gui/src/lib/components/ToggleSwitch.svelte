<script lang="ts">
  let {
    label,
    hint,
    checked,
    disabled,
    onchange,
  }: {
    label: string;
    hint?: string;
    checked: boolean;
    disabled: boolean;
    onchange: (v: boolean) => void;
  } = $props();
</script>

<div class="row">
  <div>
    {label}{#if hint}<small>{hint}</small>{/if}
  </div>
  <button
    role="switch"
    aria-checked={checked}
    aria-label={label}
    {disabled}
    onclick={() => onchange(!checked)}
  ></button>
</div>

<style>
  button,
  button:hover:enabled {
    width: 36px;
    height: 20px;
    border-radius: 12px;
    background: var(--muted);
    flex: none;
    padding: 3px;
  }
  button:before {
    content: "";
    display: block;
    background: var(--bg);
    width: 14px;
    height: 14px;
    border-radius: 50%;
    transition: transform 0.15s;
  }
  button[aria-checked="true"],
  button[aria-checked="true"]:hover {
    background: var(--accent);
  }
  button[aria-checked="true"]:before {
    transform: translateX(16px);
    background: var(--ink);
  }
  button:hover:enabled {
    outline: 1px solid var(--text);
  }
</style>
