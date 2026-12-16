<script lang="ts">
  import { time } from "@haze/ui/format";
  import { api, type QueueView } from "../api";
  import { store } from "../store.svelte";
  import { longpress } from "../longpress";
  import Cover from "../components/Cover.svelte";
  import { Users, X } from "@lucide/svelte";

  let q = $state<QueueView | null>(null);

  $effect(() => {
    store.player.queueVersion;
    api.queue().then((v) => (q = v));
  });

  const cur = $derived(q?.currentIndex ?? -1);
  const t = $derived(store.together);
  const shared = $derived(t.state === "on" ? [t.current, ...t.queue].filter((i) => i !== null) : []);
  const pendingEphemeral = $derived(q ? q.entries.slice(cur + 1).some((e) => e.ephemeral) : false);
</script>

<div class="scroller">
  <div class="page">
    <h1 class="page-title">Queue</h1>
    <div class="page-sub">{q?.context || "Nothing playing"}</div>
    {#if pendingEphemeral}
      <button class="pill" onclick={() => api.queueAction("clear")}>Clear queued songs</button>
    {/if}
  </div>

  {#if shared.length}
    <div class="label together"><Users size={14} /> Together</div>
    <div class="hint">Plays for everyone in the room. When it runs out, everyone goes back to their own.</div>
    {#each shared as item, k (item.id)}
      <div class="row shared" class:current={k === 0 && !!t.current}>
        <div class="text">
          <div class="title ellipsis">{item.title}</div>
          <div class="sub ellipsis">{item.artist || "Unknown artist"} · {item.mine ? "added by you" : `added by ${item.by}`}</div>
        </div>
        <div class="dur">{item.durationMs ? time(item.durationMs / 1000) : ""}</div>
        <button
          class="icon-btn press"
          aria-label={k === 0 && t.current ? "Stop it for everyone" : "Remove from the together queue"}
          onclick={() => store.togetherRemove(item.id)}><X size={18} /></button
        >
      </div>
    {/each}
  {/if}

  {#if q && q.entries.length}
    {#each q.entries as e, i (e.uid)}
      {#if i === cur + 1}<div class="label">Up next</div>{/if}
      <button
        class="row press"
        class:current={i === cur}
        class:played={i < cur}
        onclick={() => api.queueAction("jump", i)}
        use:longpress={() => store.open({ kind: "song", song: e.song, queueIndex: i })}
      >
        <Cover song={e.song} size={46} radius={8} />
        <div class="text">
          <div class="title ellipsis">{e.song.title}</div>
          <div class="sub ellipsis">
            {#if e.ephemeral}<span class="tag">Queued</span>{/if}
            {e.song.artist || "Unknown artist"}
          </div>
        </div>
        <div class="dur">{time(e.song.durationMs / 1000)}</div>
      </button>
    {/each}
  {:else}
    <div class="empty"><h3>The queue is empty</h3><p>Tap a song to start.</p></div>
  {/if}
  <div class="spacer-bottom"></div>
</div>

<style>
  .scroller {
    height: 100%;
    overflow-y: auto;
  }
  .pill {
    margin-bottom: 6px;
  }
  .label {
    padding: 14px 16px 6px;
    font-size: 12.5px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-3);
  }
  .together {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--accent);
  }
  .hint {
    padding: 0 16px 6px;
    font-size: 12.5px;
    color: var(--text-3);
  }
  .row.shared {
    padding-right: 6px;
  }
  .row {
    width: 100%;
    height: 64px;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 0 16px;
    text-align: left;
  }
  .played {
    opacity: 0.45;
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  .title {
    font-weight: 550;
  }
  .current .title {
    color: var(--accent);
  }
  .sub {
    font-size: 13px;
    color: var(--text-2);
    margin-top: 2px;
  }
  .tag {
    color: var(--accent);
    margin-right: 4px;
  }
  .dur {
    font-size: 12.5px;
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }
</style>
