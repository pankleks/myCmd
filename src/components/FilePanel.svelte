<script lang="ts">
  import { fileNameWithoutExtension } from '../utils/fileName';
  import LocationPicker from './LocationPicker.svelte';
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import { icons } from '../utils/uiIcons';
  import { fileIcon } from '../utils/fileIcon';
  import type { PanelState, Root, Column } from '../filesystem/types';
  import {
    commander,
    openLocation,
    rows,
    toggle,
    open,
    sort,
    sources,
    dirSizing,
    type Side,
  } from '../state/commander.svelte';
  import { bytes, date, plural } from '../utils/format';
  import { displayPath } from '../utils/paths';
  import {
    locationLabel,
    searchSession,
    parseLocation,
    isLocalPath,
  } from '../filesystem/providers';
  import { resizeColumn } from '../utils/resizeColumns';
  import { preferences } from '../state/preferences.svelte';
  import { api, errorMessage } from '../filesystem/api';
  let {
    panel = $bindable(),
    side,
    roots,
    hidden = false,
    oncontext,
    onconnections,
    ondragerror,
  }: {
    panel: PanelState;
    side: Side;
    roots: Root[];
    hidden?: boolean;
    oncontext?: (side: Side, x: number, y: number, item: boolean) => void;
    onconnections?: (side: Side, target?: string) => void;
    ondragerror?: (error: unknown) => void;
  } = $props();
  let scroller: HTMLDivElement;
  let header: HTMLDivElement;
  let scrollTop = $state(0);
  let scrollbarWidth = $state(0);
  let height = $state(400);
  let extensionWidth = $state(46);
  let resizing = $state<{
    index: number;
    pointerId: number;
    startX: number;
    startWidths: number[];
  } | null>(null);
  const minimumColumnWidths = [80, 46, 72, 170];
  let columnTemplate = $derived(
    preferences.columnWidths
      ?.map((width, i) => `minmax(${minimumColumnWidths[i]}px, ${width}fr)`)
      .join(' '),
  );
  let rowHeight = $derived(26 + preferences.fileRowSpacing);
  let items = $derived(rows(panel));
  let start = $derived(Math.max(0, Math.floor(scrollTop / rowHeight) - 8));
  let end = $derived(
    Math.min(items.length, start + Math.ceil(height / rowHeight) + 16),
  );
  let active = $derived(commander.activePanel === side);
  let searchResults = $derived(!!searchSession(panel.path));
  $effect(() => {
    const extensions = new Set(
      items
        .filter((entry) => entry.type !== 'directory')
        .map((entry) => entry.extension),
    );
    preferences.fileFontSize;
    void tick().then(() => {
      if (!scroller) return;
      const context = document.createElement('canvas').getContext('2d');
      if (!context) return;
      context.font = getComputedStyle(scroller).font;
      let width = 46;
      for (const extension of extensions)
        width = Math.max(
          width,
          Math.ceil(context.measureText(extension).width) + 14,
        );
      extensionWidth = width;
    });
  });
  $effect(() => {
    items.length;
    height;
    preferences.columnWidths;
    void tick().then(() => {
      if (scroller)
        scrollbarWidth = scroller.offsetWidth - scroller.clientWidth;
    });
  });
  $effect(() => {
    const y = panel.cursor * rowHeight;
    if (scroller) {
      if (y < scroller.scrollTop) scroller.scrollTop = y;
      else if (y + rowHeight > scroller.scrollTop + height)
        scroller.scrollTop = y + rowHeight - height;
    }
  });
  // Dragging rows out to other applications starts a native file drag.
  let pressed: { path: string; x: number; y: number } | null = null;
  let dragged = false;
  function press(event: MouseEvent, path: string) {
    dragged = false;
    pressed =
      event.button === 0 && !event.shiftKey && !event.ctrlKey && !event.metaKey
        ? { path, x: event.clientX, y: event.clientY }
        : null;
  }
  function drag(event: MouseEvent) {
    if (!pressed) return;
    if (!(event.buttons & 1)) return void (pressed = null);
    if (Math.hypot(event.clientX - pressed.x, event.clientY - pressed.y) < 5)
      return;
    const index = items.findIndex((entry) => entry.path === pressed?.path);
    pressed = null;
    const entry = items[index];
    if (!entry || entry.parentEntry) return;
    const paths = (
      panel.selected.has(entry.path) ? sources(panel) : [entry]
    ).map((row) => row.path);
    if (!paths.every(isLocalPath)) return;
    // The native drag swallows the mouse-up, so a late click must not reset
    // the selection.
    dragged = true;
    commander.activePanel = side;
    panel.cursor = index;
    scroller.focus();
    api.startFileDrag(paths).catch((error) => ondragerror?.(error));
  }
  function click(event: MouseEvent, index: number) {
    if (dragged) return void (dragged = false);
    commander.activePanel = side;
    if (event.shiftKey) {
      const next = new Set(panel.selected);
      for (
        let i = Math.min(panel.cursor, index);
        i <= Math.max(panel.cursor, index);
        i++
      )
        if (!items[i].parentEntry) next.add(items[i].path);
      panel.selected = next;
    } else if (event.ctrlKey || event.metaKey) toggle(panel, items[index]);
    else panel.selected = new Set();
    panel.cursor = index;
    scroller.focus();
  }
  function context(event: MouseEvent | KeyboardEvent) {
    if (!oncontext) return;
    event.preventDefault();
    event.stopPropagation();
    commander.activePanel = side;
    const keyboard = event instanceof KeyboardEvent;
    const row = keyboard
      ? scroller.querySelector<HTMLElement>('.file-row.cursor')
      : (event.target as HTMLElement).closest<HTMLElement>('.file-row');
    const index = row ? Number(row.dataset.index) : -1;
    const item = items[index];
    if (item) {
      if (!panel.selected.has(item.path)) panel.selected = new Set();
      panel.cursor = index;
    }
    scroller.focus();
    const rect = (row ?? scroller).getBoundingClientRect();
    oncontext(
      side,
      keyboard ? rect.left + 24 : event.clientX,
      keyboard ? rect.bottom : event.clientY,
      !!item && !item.parentEntry,
    );
  }
  const columns: { column: Column; label: string }[] = [
    { column: 'name', label: 'Name' },
    { column: 'extension', label: 'Ext' },
    { column: 'size', label: 'Size' },
    { column: 'modified', label: 'Date' },
  ];

  function measureColumns() {
    const header = document.querySelector(`#panel-${side} .columns`);
    return header
      ? Array.from(
          header.children,
          (cell) => cell.getBoundingClientRect().width,
        )
      : [];
  }

  function startResize(event: PointerEvent, index: number) {
    if (event.button !== 0) return;
    const widths = measureColumns();
    if (widths.length !== columns.length) return;
    event.preventDefault();
    event.stopPropagation();
    preferences.columnWidths = widths;
    resizing = {
      index,
      pointerId: event.pointerId,
      startX: event.clientX,
      startWidths: widths,
    };
    event.currentTarget instanceof HTMLElement &&
      event.currentTarget.setPointerCapture(event.pointerId);
  }

  function moveResize(event: PointerEvent, index: number) {
    if (
      !resizing ||
      resizing.index !== index ||
      resizing.pointerId !== event.pointerId
    )
      return;
    event.preventDefault();
    preferences.columnWidths = resizeColumn(
      resizing.startWidths,
      minimumColumnWidths,
      index,
      event.clientX - resizing.startX,
    );
  }

  function keyboardResize(event: KeyboardEvent, index: number) {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    const widths = preferences.columnWidths ?? measureColumns();
    if (widths.length !== columns.length) return;
    event.preventDefault();
    event.stopPropagation();
    preferences.columnWidths = resizeColumn(
      widths,
      minimumColumnWidths,
      index,
      event.key === 'ArrowRight' ? 16 : -16,
    );
  }

  function syncHeaderScroll() {
    scrollTop = scroller.scrollTop;
    if (header) header.scrollLeft = scroller.scrollLeft;
  }
</script>

<svelte:window onmousemove={drag} onmouseup={() => (pressed = null)} />

<section
  id={`panel-${side}`}
  class:active
  class:resizing={resizing !== null}
  class:custom-columns={preferences.columnWidths !== null}
  class:search-results={searchResults}
  class:panel-hidden={hidden}
  class="panel"
  style:--panel-column-template={columnTemplate}
  style:--panel-extension-width={`${extensionWidth}px`}
  aria-label={side === 'left' ? 'Left panel' : 'Right panel'}
  onfocusin={() => (commander.activePanel = side)}
>
  <LocationPicker
    path={panel.path}
    label={locationLabel(panel.path)}
    {roots}
    {side}
    onconnections={onconnections ? () => onconnections?.(side) : undefined}
    onnavigate={async (path) => {
      commander.activePanel = side;
      const failure = await openLocation(panel, path);
      if (
        parseLocation(path).kind === 'sftp' &&
        failure &&
        typeof failure === 'object' &&
        'code' in failure &&
        failure.code === 'sftp_disconnected'
      ) {
        panel.error = undefined;
        onconnections?.(side, path);
        return;
      }
      if (!panel.error) scroller.focus();
    }}
    onescape={() => scroller.focus()}
  />
  <div
    class="columns"
    role="row"
    bind:this={header}
    style:padding-right={`${scrollbarWidth}px`}
  >
    {#each columns as item, index}
      <!-- The header cell carries the role; the button stays a button. -->
      <div
        class="column-heading"
        role="columnheader"
        aria-sort={panel.sort.column === item.column
          ? panel.sort.direction === 'asc'
            ? 'ascending'
            : 'descending'
          : 'none'}
      >
        <button
          type="button"
          onclick={() => sort(panel, item.column)}
          ondblclick={() => (preferences.columnWidths = null)}
          title={`Sort by ${item.label}; click again to reverse. Double-click to reset column widths.`}
          >{item.label}{#if panel.sort.column === item.column}<Icon
              icon={icons[
                panel.sort.direction === 'asc' ? 'chevron-up' : 'chevron-down'
              ]}
              width="14"
              height="14"
            />{/if}</button
        >
        {#if index < columns.length - 1 && !searchResults}
          <button
            type="button"
            class="column-resizer"
            aria-label={`Resize ${item.label} column`}
            aria-keyshortcuts="ArrowLeft ArrowRight"
            title={`Resize ${item.label} column with the mouse or arrow keys. Double-click a column header to reset widths.`}
            tabindex="0"
            onpointerdown={(event) => startResize(event, index)}
            onpointermove={(event) => moveResize(event, index)}
            onpointerup={() => (resizing = null)}
            onpointercancel={() => (resizing = null)}
            onkeydown={(event) => keyboardResize(event, index)}
            ondblclick={() => (preferences.columnWidths = null)}
          ></button>
        {/if}
      </div>
    {/each}
    {#if searchResults}<div class="column-heading search-location-heading">
        Location
      </div>{/if}
  </div>
  <div
    class="file-list"
    id={`list-${side}`}
    bind:this={scroller}
    bind:clientHeight={height}
    onscroll={syncHeaderScroll}
    role="listbox"
    aria-label="Files and folders"
    aria-multiselectable="true"
    aria-busy={panel.loading}
    tabindex={active ? 0 : -1}
    onfocus={() => (commander.activePanel = side)}
    oncontextmenu={context}
    onkeydown={(event) => {
      if (
        event.key === 'ContextMenu' ||
        (event.key === 'F10' &&
          event.shiftKey &&
          !event.ctrlKey &&
          !event.altKey &&
          !event.metaKey)
      )
        context(event);
    }}
    aria-activedescendant={items[panel.cursor]
      ? `${side}-${panel.cursor}`
      : undefined}
  >
    <div style:height={`${start * rowHeight}px`}></div>
    {#each items.slice(start, end) as entry, offset (entry.path)}
      {@const index = start + offset}
      <div
        id={`${side}-${index}`}
        data-index={index}
        role="option"
        aria-selected={panel.selected.has(entry.path)}
        tabindex="-1"
        class="file-row"
        style:height={`${rowHeight}px`}
        class:cursor={panel.cursor === index}
        class:selected={panel.selected.has(entry.path)}
        class:directory={entry.type === 'directory'}
        class:hidden-entry={entry.hidden}
        onclick={(e) => click(e, index)}
        onmousedown={(e) => {
          // Keep focus (and panel activation) deferred until click, so the
          // stale cursor doesn't flash before jumping to the clicked row.
          if (e.button === 0) e.preventDefault();
          press(e, entry.path);
        }}
        ondblclick={() => void open(panel, entry)}
        onkeydown={(e) => {
          if (e.key === 'Enter') {
            e.stopPropagation();
            void open(panel, entry);
          }
        }}
        title={displayPath(entry.path)}
      >
        <span class="filename"
          ><span class="file-icon" aria-hidden="true"
            >{#if entry.parentEntry}
              <Icon
                icon={fileIcon(entry.name, true, true)}
                width="16"
                height="16"
              />
            {:else if entry.type === 'directory'}
              <Icon icon={fileIcon(entry.name, true)} width="16" height="16" />
            {:else if entry.type === 'symlink'}
              ↗
            {:else}
              <Icon icon={fileIcon(entry.name)} width="16" height="16" />
            {/if}</span
          >{entry.type === 'directory'
            ? `[${entry.name}]`
            : fileNameWithoutExtension(entry.name, entry.extension)}</span
        >
        <span title={entry.extension}
          >{entry.type === 'directory' ? '' : entry.extension}</span
        >
        <span class="size"
          >{entry.parentEntry
            ? ''
            : entry.type === 'directory'
              ? dirSizing.paths.includes(entry.path)
                ? '?'
                : entry.size > 0
                  ? bytes(entry.size)
                  : '<DIR>'
              : bytes(entry.size)}</span
        >
        <span>{entry.parentEntry ? '' : date(entry.modified)}</span>
        {#if searchResults}<span title={entry.path}
            >{entry.parentEntry
              ? ''
              : displayPath(entry.path.replace(/[\\/][^\\/]+$/, ''))}</span
          >{/if}
      </div>
    {/each}
    <div
      style:height={`${Math.max(0, items.length - end) * rowHeight}px`}
    ></div>
    <!-- The '..' row alone still means the folder has no items. -->
    {#if !panel.loading && !items.some((entry) => !entry.parentEntry)}<div
        class="empty"
      >
        {#if panel.entries.length}
          {searchResults
            ? 'All matches are hidden files'
            : 'This folder has only hidden files'}. Press Ctrl+H to show them.
        {:else}
          {searchResults
            ? 'No matches found'
            : panel.skippedEntries
              ? 'No readable items in this folder'
              : 'This folder is empty'}
        {/if}
      </div>{/if}
  </div>
  {#if panel.error}<div class="panel-error" role="alert">
      {panel.error}
      {#if parseLocation(panel.path).kind === 'sftp' && onconnections}<button
          type="button"
          onclick={() => onconnections?.(side)}>Reconnect…</button
        >{/if}
    </div>{/if}
  {#if panel.skippedEntries}
    <details class="panel-warning">
      <summary>{panel.skippedEntries} entries could not be listed</summary>
      <ul>
        {#each panel.warnings ?? [] as warning}<li>
            {errorMessage(warning)}
          </li>{/each}
      </ul>
      {#if panel.skippedEntries > (panel.warnings?.length ?? 0)}<p>
          Showing the first {panel.warnings?.length ?? 0} warnings.
        </p>{/if}
    </details>
  {/if}
  {#if commander.quickFind?.side === side}
    <div class="quick-find" role="status">
      <span>Quick find:</span><span class="quick-find-query"
        >{commander.quickFind.query}</span
      >{#if !commander.quickFind.matched}<span class="quick-find-miss"
          >no match</span
        >{/if}
    </div>
  {/if}
  <div class="panel-status">
    <span
      >{panel.loading
        ? 'Loading…'
        : plural(items.filter((e) => !e.parentEntry).length, 'item')}</span
    ><span
      >{panel.selected.size} selected · {bytes(
        panel.entries
          .filter((e) => panel.selected.has(e.path))
          .reduce((n, e) => n + e.size, 0),
      )}</span
    >
  </div>
</section>
