<script lang="ts">
  import { Folder, Search, X } from "@lucide/svelte";
  import { normalizeSearch, plural, songCount } from "../format";
  import { api } from "../api";
  import { store } from "../store.svelte";
  import { pullToRefresh } from "../pull";
  import { longpress } from "../longpress";
  import Cover from "../components/Cover.svelte";

  // Busca carpetas (por nombre o por donde estan), no canciones.
  let query = $state("");
  const shown = $derived.by(() => {
    const q = normalizeSearch(query.trim());
    if (!q) return store.folders;
    return store.folders.filter((f) => normalizeSearch(`${f.name} ${f.path}`).includes(q));
  });
</script>

<div class="scroller" use:pullToRefresh={() => api.rescan()}>
  <div class="page">
    <h1 class="page-title">Folders</h1>
    <div class="page-sub">{plural(store.folders.length, "folder", "folders")} · long-press one to hide it</div>

    <label class="search">
      <Search size={18} />
      <input type="search" placeholder="Search folders" bind:value={query} />
      {#if query}<button class="tap" aria-label="Clear" onclick={() => (query = "")}><X size={18} /></button>{/if}
    </label>

    {#if query.trim() && !shown.length}
      <div class="none">No folder matches "{query.trim()}".</div>
    {/if}

    <div class="list">
      {#each shown as f (f.path)}
        <button
          class="folder press"
          onclick={() => store.open({ kind: "folder", path: f.path })}
          use:longpress={() => store.open({ kind: "folderOptions", path: f.path })}
        >
          {#if f.coverSong}
            <Cover song={f.coverSong} size={56} radius={12} />
          {:else}
            <div class="icon"><Folder size={26} /></div>
          {/if}
          <div class="text">
            <div class="name ellipsis">{f.name}</div>
            <div class="sub ellipsis">{songCount(f.songs.length)} · {f.path || "/"}</div>
          </div>
        </button>
      {/each}
    </div>
  </div>
  <div class="spacer-bottom"></div>
</div>

<style>
  .scroller {
    height: 100%;
    overflow-y: auto;
  }
  .page-sub {
    margin-bottom: 14px;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 46px;
    padding: 0 14px;
    margin-bottom: 8px;
    border-radius: calc(14px * var(--rs));
    background: rgb(var(--ov) / 0.07);
    border: var(--border) solid var(--line);
    color: var(--text-2);
  }
  .search input {
    flex: 1;
    min-width: 0;
    background: none;
    border: 0;
    padding: 0;
    color: var(--text);
  }
  .search input::-webkit-search-cancel-button {
    display: none;
  }
  .none {
    padding: 16px 0;
    color: var(--text-2);
    font-size: 14px;
  }
  .list {
    margin: 0 -16px;
  }
  .folder {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 8px 16px;
    text-align: left;
  }
  .icon {
    width: 56px;
    height: 56px;
    flex: none;
    display: grid;
    place-items: center;
    border-radius: calc(12px * var(--rs));
    background: rgb(var(--ov) / 0.06);
    color: var(--folder);
  }
  .text {
    min-width: 0;
  }
  .name {
    font-weight: 600;
  }
  .sub {
    font-size: 13px;
    color: var(--text-2);
    margin-top: 2px;
  }
</style>
