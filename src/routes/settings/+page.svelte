<script lang="ts">
  // Settings window. Every change is saved immediately (no Save button).
  import { onMount } from "svelte";
  import { fly, slide } from "svelte/transition";
  // Deep import: the package index pulls every icon into the build.
  import X from "@lucide/svelte/icons/x";
  import {
    checkNewFolder,
    getUpdate,
    onUpdateAvailable,
    openReleasePage,
    type Update,
    getSettingsView,
    onSettingsChanged,
    pickFolder,
    pickSoundFile,
    saveSettings,
    setAutostart,
    testNotification,
    type AccountInfo,
    type Anchor,
    type Channel,
    type NotifySettings,
    type OnTop,
    type Settings,
    type SettingsView,
  } from "#lib/api.ts";
  import { latestRelease } from "#lib/changelog.ts";
  import { INTERVALS } from "#lib/options.ts";
  import Segmented, { type SegmentOption } from "#lib/components/Segmented.svelte";
  import ViewPreview from "#lib/components/ViewPreview.svelte";
  import { playSound, SOUNDS } from "#lib/sound.ts";

  const release = latestRelease();


  const ANCHORS: { value: Anchor; label: string }[] = [
    { value: "top-left", label: "Top left" },
    { value: "top", label: "Top centre" },
    { value: "top-right", label: "Top right" },
    { value: "left", label: "Middle left" },
    { value: "center", label: "Centre" },
    { value: "right", label: "Middle right" },
    { value: "bottom-left", label: "Bottom left" },
    { value: "bottom", label: "Bottom centre" },
    { value: "bottom-right", label: "Bottom right" },
  ];

  const AUTO_MINI_DELAYS = [
    { secs: 0, label: "Immediately" },
    { secs: 5, label: "5 seconds" },
    { secs: 10, label: "10 seconds" },
    { secs: 15, label: "15 seconds" },
    { secs: 30, label: "30 seconds" },
    { secs: 60, label: "1 minute" },
    { secs: 120, label: "2 minutes" },
    { secs: 180, label: "3 minutes" },
    { secs: 300, label: "5 minutes" },
  ];

  const CHANNELS: { key: Channel; label: string }[] = [
    { key: "ntfy", label: "ntfy" },
    { key: "apprise", label: "Apprise" },
    { key: "desktop", label: "Desktop" },
    { key: "sound", label: "Sound" },
  ];

  type EventKey = "turnDone" | "sessionReset" | "weekReset";
  type PercentKey = "sessionResetPercent" | "weekResetPercent";
  const EVENTS: { key: EventKey; label: string; percent?: PercentKey }[] = [
    { key: "turnDone", label: "Claude finished" },
    { key: "sessionReset", label: "Session reset", percent: "sessionResetPercent" },
    { key: "weekReset", label: "Weekly reset", percent: "weekResetPercent" },
  ];

  let view = $state<SettingsView | null>(null);
  /** Result of the last *Send test* per channel. */
  let testResult = $state<Partial<Record<Channel, { ok: boolean; text: string }>>>({});
  let newPath = $state("");
  let addError = $state("");
  let error = $state("");
  /** Volume shown while the slider is dragged (saved on release). */
  let dragVolume = $state<number | null>(null);

  let update = $state<Update | null>(null);

  // One page per section, picked from the tabs at the top.
  type Page = "widget" | "accounts" | "notifications" | "general" | "history" | "about";
  const PAGES: { id: Page; label: string }[] = [
    { id: "widget", label: "Widget" },
    { id: "accounts", label: "Accounts" },
    { id: "notifications", label: "Alerts" },
    { id: "general", label: "General" },
    { id: "history", label: "History" },
    { id: "about", label: "About" },
  ];
  let page = $state<Page>("widget");

  // View: mini mode and auto-minimise as one choice. An auto level wins
  // (it switches mini mode itself), otherwise mini mode decides.
  type ViewMode = "full" | "mini" | "auto-collapse" | "auto-mini";
  const VIEWS: { id: ViewMode; label: string; hint: string }[] = [
    { id: "full", label: "Full", hint: "Every account in full." },
    { id: "mini", label: "Mini", hint: "One line of session rings." },
    {
      id: "auto-collapse",
      label: "Auto-collapse",
      hint: "Accounts with no Claude Code session working collapse to one line. Never goes mini.",
    },
    {
      id: "auto-mini",
      label: "Auto-minimise",
      hint: "Goes mini while no Claude Code session is working and back when one starts. Idle accounts collapse too.",
    },
  ];
  const viewMode = $derived.by((): ViewMode => {
    const s = view?.settings;
    if (s?.autoMode === "mini") return "auto-mini";
    if (s?.autoMode === "collapse") return "auto-collapse";
    return s?.miniMode ? "mini" : "full";
  });

  /** Hover picture per window mode (snippets below the script). */
  const previews = {
    full: previewFull,
    mini: previewMini,
    "auto-collapse": previewAutoCollapse,
    "auto-mini": previewAutoMini,
  };

  /** Both settings in one save. Auto-minimise sets mini mode from the
   *  sessions itself (Rust), so it's left alone there. */
  function setViewMode(mode: ViewMode) {
    save((s) => {
      if (mode === "auto-mini") {
        s.autoMode = "mini";
        return;
      }
      s.autoMode = mode === "auto-collapse" ? "collapse" : "off";
      s.miniMode = mode === "mini";
    });
  }
  let pageEl: HTMLElement;

  /** Transition length, or 0 for reduced motion. */
  function motion(ms: number) {
    return matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : ms;
  }

  onMount(() => {
    load();
    getUpdate().then((u) => (update = u));
    const unlisten = [
      onSettingsChanged(() => load()),
      onUpdateAvailable((u) => (update = u)),
    ];
    return () => unlisten.forEach((p) => p.then((f) => f()));
  });

  async function load() {
    view = await getSettingsView();
  }

  /** Whole days, 0 or more; anything else puts the saved value back. */
  function setRetention(input: HTMLInputElement) {
    const days = Number(input.value);
    if (input.value.trim() === "" || !Number.isInteger(days) || days < 0 || days > 36_500) {
      input.value = String(view?.settings.historyRetentionDays ?? 90);
      return;
    }
    save((s) => (s.historyRetentionDays = days));
  }

  /** Whole percent 1–100; anything else puts the saved value back. */
  function setPercent(input: HTMLInputElement, key: PercentKey) {
    const pct = Number(input.value);
    if (input.value.trim() === "" || !Number.isInteger(pct) || pct < 1 || pct > 100) {
      input.value = String(view?.settings.notifications[key] ?? 90);
      return;
    }
    save((s) => (s.notifications[key] = pct));
  }

  function saveNotify(change: (n: NotifySettings) => void) {
    return save((s) => change(s.notifications));
  }

  async function sendTest(channel: Channel) {
    testResult[channel] = { ok: true, text: channel === "sound" ? "Playing…" : "Sending…" };
    try {
      if (channel === "sound") {
        if (!view) return;
        await playSound($state.snapshot(view.settings.notifications.sound));
        testResult[channel] = { ok: true, text: "Played." };
        return;
      }
      await testNotification(channel);
      testResult[channel] = { ok: true, text: "Sent." };
    } catch (e) {
      testResult[channel] = { ok: false, text: String(e) };
    }
  }

  /** Rust saves the picked file (and selects it); the page reloads on the
   *  `settings-changed` event. */
  async function chooseSoundFile() {
    await pickSoundFile();
  }

  /** Saves run one after another, each from the view the previous one
   *  returned, so quick edits (a label, then a checkbox) don't undo each
   *  other. Rust only applies what the edit changed (`saveSettings`). */
  let saving: Promise<void> = Promise.resolve();
  function save(change: (s: Settings) => void): Promise<void> {
    saving = saving.then(async () => {
      if (!view) return;
      const base: Settings = $state.snapshot(view.settings);
      const next: Settings = structuredClone(base);
      change(next);
      try {
        view = await saveSettings(base, next);
        error = "";
      } catch (e) {
        error = `Couldn't save settings: ${e}`;
      }
    });
    return saving;
  }

  function setLabel(account: AccountInfo, label: string) {
    save((s) => {
      if (label.trim()) s.labels[account.id] = label.trim();
      else delete s.labels[account.id];
    });
  }

  function setShown(account: AccountInfo, shown: boolean) {
    save((s) => {
      s.hidden = s.hidden.filter((id) => id !== account.id);
      if (!shown) s.hidden.push(account.id);
    });
  }

  function remove(account: AccountInfo) {
    save((s) => {
      s.manualDirs = s.manualDirs.filter((d) => d !== account.id);
      s.hidden = s.hidden.filter((id) => id !== account.id);
      delete s.labels[account.id];
    });
  }

  async function browse() {
    const path = await pickFolder();
    if (path) {
      newPath = path;
      await add();
    }
  }

  async function add() {
    addError = "";
    if (!view || !newPath.trim()) return;
    let path: string;
    try {
      path = await checkNewFolder(newPath);
    } catch (e) {
      addError = String(e);
      return;
    }
    await save((s) => s.manualDirs.push(path));
    newPath = "";
  }

  async function toggleAutostart(enabled: boolean) {
    try {
      view = await setAutostart(enabled);
      error = "";
    } catch (e) {
      error = `Couldn't change start at login: ${e}`;
      await load();
    }
  }
</script>

{#snippet previewFull()}<ViewPreview mode="full" />{/snippet}
{#snippet previewMini()}<ViewPreview mode="mini" />{/snippet}
{#snippet previewAutoCollapse()}<ViewPreview mode="auto-collapse" />{/snippet}
{#snippet previewAutoMini()}<ViewPreview mode="auto-mini" />{/snippet}

{#snippet test(channel: Channel, disabled: boolean)}
  <div class="row">
    <button class="small" {disabled} onclick={() => sendTest(channel)}
      >{channel === "sound" ? "Play" : "Send test"}</button
    >
    {#if testResult[channel]}
      <span class={testResult[channel]?.ok ? "hint" : "error"}>{testResult[channel]?.text}</span>
    {/if}
  </div>
{/snippet}

<div class="tabs" role="tablist" aria-label="Settings pages">
  {#each PAGES as p (p.id)}
    <button
      role="tab"
      id="tab-{p.id}"
      aria-selected={page === p.id}
      aria-controls="page"
      class:selected={page === p.id}
      onclick={() => {
        page = p.id;
        pageEl.scrollTop = 0;
      }}
    >
      {p.label}
      {#if p.id === "about" && update}<span class="dot" aria-label="(update available)"></span>{/if}
    </button>
  {/each}
</div>

<div class="page" id="page" bind:this={pageEl} role="tabpanel" aria-labelledby="tab-{page}">
  {#if error}
    <!-- Fixed to the window's top edge, so it's seen however far down the change was made. -->
    <div class="toast" role="alert" transition:fly={{ y: -12, duration: motion(160) }}>
      <span>{error}</span>
      <button class="icon-button" aria-label="Dismiss" title="Dismiss" onclick={() => (error = "")}>
        <X size={14} />
      </button>
    </div>
  {/if}
  {#if view}
    {#if page === "widget"}
    <section>
      <!-- One control for mini mode and auto-minimise; the widget's minimise
           button and its hover menu change the same settings. Hovering an
           option shows an outline of it with two accounts. -->
      <span class="group-label">Window mode</span>
      <Segmented
        label="Window mode"
        value={viewMode}
        onselect={setViewMode}
        options={VIEWS.map((v) => ({ value: v.id, label: v.label, preview: previews[v.id] }))}
      />
      <p class="hint">{VIEWS.find((v) => v.id === viewMode)?.hint}</p>
      {#if viewMode === "auto-mini"}
        <label class="field" transition:slide={{ duration: motion(180) }}>
          <span>Minimise widget after</span>
          <select
            class="select"
            value={view.settings.autoMiniDelaySecs}
            onchange={(e) => {
              const v = Number(e.currentTarget.value);
              save((s) => (s.autoMiniDelaySecs = v));
            }}
          >
            {#each AUTO_MINI_DELAYS as opt (opt.secs)}
              <option value={opt.secs}>{opt.label}</option>
            {/each}
            {#if !AUTO_MINI_DELAYS.some((o) => o.secs === view?.settings.autoMiniDelaySecs)}
              <option value={view.settings.autoMiniDelaySecs}>{view.settings.autoMiniDelaySecs} seconds</option>
            {/if}
          </select>
        </label>
      {/if}
      {#if viewMode === "auto-collapse" || viewMode === "auto-mini"}
        <label
          class="field"
          title="With Auto-minimise, a delay not shorter than Minimise widget after is never seen: the widget goes mini first"
          transition:slide={{ duration: motion(180) }}
        >
          <span>Collapse idle accounts after</span>
          <select
            class="select"
            value={view.settings.collapseIdleDelaySecs}
            onchange={(e) => {
              const v = Number(e.currentTarget.value);
              save((s) => (s.collapseIdleDelaySecs = v));
            }}
          >
            {#each AUTO_MINI_DELAYS as opt (opt.secs)}
              <option value={opt.secs}>{opt.label}</option>
            {/each}
            {#if !AUTO_MINI_DELAYS.some((o) => o.secs === view?.settings.collapseIdleDelaySecs)}
              <option value={view.settings.collapseIdleDelaySecs}>{view.settings.collapseIdleDelaySecs} seconds</option>
            {/if}
          </select>
        </label>
      {/if}
      <!-- Same setting as the widget's pin and its hover menu. -->
      <span class="group-label">Keep on top</span>
      <Segmented
        label="Keep on top"
        value={view.settings.keepOnTop}
        onselect={(v) => save((s) => (s.keepOnTop = v))}
        options={[
          { value: "off", label: "Off", tip: "Other windows can cover the widget." },
          { value: "always", label: "Always", tip: "The widget stays above other windows." },
          {
            value: "working",
            label: "While working",
            tip: "Above other windows only while a Claude Code session is working.",
          },
        ] satisfies SegmentOption<OnTop>[]}
      />
      <label
        class="field"
        title="The point of the widget that stays put when it changes size, e.g. when minimising or collapsing an account. Not on Wayland."
      >
        <span>Anchor to</span>
        <select
          class="select"
          value={view.settings.widgetAnchor}
          onchange={(e) => {
            const v = e.currentTarget.value as Anchor;
            save((s) => (s.widgetAnchor = v));
          }}
        >
          {#each ANCHORS as opt (opt.value)}
            <option value={opt.value}>{opt.label}</option>
          {/each}
        </select>
      </label>
      <p class="hint">The part of the widget that stays put when it resizes.</p>
      <label class="check">
        <input
          type="checkbox"
          checked={view.settings.transparent}
          onchange={(e) => {
            const v = e.currentTarget.checked;
            save((s) => (s.transparent = v));
          }}
        />
        Transparent background
      </label>
    </section>
    {/if}

    {#if page === "accounts"}
    <section>
      <p class="hint">
        Each account is a Claude config folder. <code>~/.claude</code> and <code>~/.claude-*</code> are found
        automatically; use <code>CLAUDE_CONFIG_DIR=…&nbsp;claude</code> to log in another account.
      </p>

      {#each view.accounts as account (account.id)}
        <div class="account" class:hidden={account.hidden}>
          <div class="row">
            <input
              class="label"
              type="text"
              aria-label="Label for {account.dir}"
              placeholder={account.autoLabel}
              value={view.settings.labels[account.id] ?? ""}
              onchange={(e) => setLabel(account, e.currentTarget.value)}
            />
            <label class="check" title="Show this account in the widget and tray">
              <input
                type="checkbox"
                checked={!account.hidden}
                onchange={(e) => setShown(account, e.currentTarget.checked)}
              />
              Show
            </label>
            {#if account.source === "manual"}
              <button class="small" onclick={() => remove(account)}>Remove</button>
            {/if}
          </div>
          <div class="meta">
            <span class="path" title={account.dir}>{account.dir}</span>
            {#if !account.loggedIn}<span class="badge">not logged in</span>{/if}
            {#if account.source === "manual"}<span class="badge muted">added</span>{/if}
          </div>
        </div>
      {:else}
        <p class="hint">No accounts found yet.</p>
      {/each}

      <form
        class="row add"
        onsubmit={(e) => {
          e.preventDefault();
          add();
        }}
      >
        <input type="text" placeholder="Add folder, e.g. ~/.claude-work" bind:value={newPath} />
        <button type="button" onclick={browse}>Browse…</button>
        <button type="submit" disabled={!newPath.trim()}>Add</button>
      </form>
      {#if addError}<p class="error">{addError}</p>{/if}
    </section>
    {/if}

    {#if page === "notifications"}
    <section>
      <p class="hint">
        Alerts include the account label (by default its email address). ntfy.sh topics are public: pick a
        hard-to-guess topic or use a token.
      </p>

      <h3>ntfy</h3>
      <label class="field kv">
        <span>Server</span>
        <input
          type="text"
          placeholder="https://ntfy.sh"
          value={view.settings.notifications.ntfy.server}
          onchange={(e) => {
            const v = e.currentTarget.value;
            saveNotify((n) => (n.ntfy.server = v));
          }}
        />
      </label>
      <label class="field kv">
        <span>Topic</span>
        <input
          type="text"
          placeholder="Not set (off)"
          value={view.settings.notifications.ntfy.topic}
          onchange={(e) => {
            const v = e.currentTarget.value;
            saveNotify((n) => (n.ntfy.topic = v));
          }}
        />
      </label>
      <label class="field kv">
        <span>Token</span>
        <input
          type="password"
          placeholder="Optional"
          value={view.settings.notifications.ntfy.token ?? ""}
          onchange={(e) => {
            const v = e.currentTarget.value || null;
            saveNotify((n) => (n.ntfy.token = v));
          }}
        />
      </label>
      {@render test("ntfy", !view.settings.notifications.ntfy.topic)}

      <h3>Apprise API</h3>
      <label class="field kv">
        <span>URL</span>
        <input
          type="text"
          placeholder="http://host:8000/notify/<key>"
          value={view.settings.notifications.apprise.url}
          onchange={(e) => {
            const v = e.currentTarget.value;
            saveNotify((n) => (n.apprise.url = v));
          }}
        />
      </label>
      <label class="field kv">
        <span>URLs</span>
        <input
          type="text"
          placeholder="Optional, for stateless /notify"
          value={view.settings.notifications.apprise.urls}
          onchange={(e) => {
            const v = e.currentTarget.value;
            saveNotify((n) => (n.apprise.urls = v));
          }}
        />
      </label>
      {@render test("apprise", !view.settings.notifications.apprise.url)}

      <h3>Desktop</h3>
      <p class="hint">A popup from your system's notification service.</p>
      {@render test("desktop", false)}

      <h3>Sound</h3>
      <div class="row">
        <Segmented
          label="Sound"
          value={view.settings.notifications.sound.choice}
          onselect={(v) => {
            if (v === "custom" && !view?.settings.notifications.sound.customFile) {
              chooseSoundFile();
              return;
            }
            saveNotify((n) => (n.sound.choice = v));
          }}
          options={[
            ...SOUNDS.map((snd) => ({ value: snd.id, label: snd.label })),
            { value: "custom", label: "Custom file…" },
          ]}
        />
        {#if view.settings.notifications.sound.choice === "custom"}
          <button class="small" onclick={chooseSoundFile}>Choose…</button>
        {/if}
      </div>
      {#if view.settings.notifications.sound.choice === "custom" && view.settings.notifications.sound.customFile}
        <p class="hint path" title={view.settings.notifications.sound.customFile}>
          {view.settings.notifications.sound.customFile}
        </p>
      {/if}
      <label class="field kv">
        <span>Volume</span>
        <input
          type="range"
          min="0"
          max="100"
          step="5"
          value={view.settings.notifications.sound.volume}
          oninput={(e) => (dragVolume = Number(e.currentTarget.value))}
          onchange={(e) => {
            const v = Number(e.currentTarget.value);
            saveNotify((n) => (n.sound.volume = v)).then(() => (dragVolume = null));
          }}
        />
        <span class="muted">{dragVolume ?? view.settings.notifications.sound.volume}%</span>
      </label>
      {@render test("sound", false)}

      <h3>Send when</h3>
      <table class="events">
        <thead>
          <tr>
            <th></th>
            {#each CHANNELS as ch (ch.key)}<th>{ch.label}</th>{/each}
          </tr>
        </thead>
        <tbody>
          {#each EVENTS as ev (ev.key)}
            <tr>
              <td>
                {ev.label}
                {#if ev.percent}
                  {@const key = ev.percent}
                  <span class="muted">after ≥</span>
                  <input
                    type="number"
                    class="pct"
                    min="1"
                    max="100"
                    step="1"
                    aria-label="{ev.label} threshold (%)"
                    value={view.settings.notifications[key]}
                    onchange={(e) => setPercent(e.currentTarget, key)}
                  /><span class="muted">%</span>
                {/if}
              </td>
              {#each CHANNELS as ch (ch.key)}
                <td class="cell">
                  <input
                    type="checkbox"
                    aria-label="{ev.label} via {ch.label}"
                    checked={view.settings.notifications[ev.key][ch.key]}
                    onchange={(e) => {
            const v = e.currentTarget.checked;
            saveNotify((n) => (n[ev.key][ch.key] = v));
          }}
                  />
                </td>
              {/each}
            </tr>
          {/each}
        </tbody>
      </table>
      <p class="hint">
        <em>Claude finished</em>: a Claude Code session stops working. Reset alerts arrive when the limit
        resets, if it reached the threshold.
      </p>
    </section>
    {/if}

    {#if page === "general"}
    <section>
      <!-- "Off" keeps the interval, for turning auto-refresh back on. -->
      <span class="group-label">Refresh every</span>
      <Segmented
        label="Refresh every"
        value={view.settings.autoRefresh ? String(view.settings.pollIntervalSecs) : "off"}
        onselect={(v) =>
          save((s) => {
            s.autoRefresh = v !== "off";
            if (v !== "off") s.pollIntervalSecs = Number(v);
          })}
        options={[
          { value: "off", label: "Off", tip: "Only when you click ↻ in the widget." },
          ...INTERVALS.map((o) => ({ value: String(o.secs), label: o.short })),
          ...(INTERVALS.some((o) => o.secs === view?.settings.pollIntervalSecs)
            ? []
            : [
                {
                  value: String(view.settings.pollIntervalSecs),
                  label: `${view.settings.pollIntervalSecs} s`,
                },
              ]),
        ]}
      />
      <label class="check">
        <input
          type="checkbox"
          checked={view.autostart}
          onchange={(e) => toggleAutostart(e.currentTarget.checked)}
        />
        Start at login
      </label>
    </section>
    {/if}

    {#if page === "history"}
    <section>
      <label class="field">
        <span>Keep usage history for</span>
        <input
          type="number"
          class="days"
          min="0"
          max="36500"
          step="1"
          value={view.settings.historyRetentionDays}
          onchange={(e) => setRetention(e.currentTarget)}
        />
        <span>days</span>
      </label>
      <p class="hint">Stored locally for future charts. 0 keeps it forever.</p>
      <label class="check">
        <input
          type="checkbox"
          checked={view.settings.trackUsage}
          onchange={(e) => {
            const v = e.currentTarget.checked;
            save((s) => (s.trackUsage = v));
          }}
        />
        Track usage
      </label>
      <p class="hint">Limits from each refresh, fetch results and plan changes.</p>
      <label class="check">
        <input
          type="checkbox"
          checked={view.settings.trackSessions}
          onchange={(e) => {
            const v = e.currentTarget.checked;
            save((s) => (s.trackSessions = v));
          }}
        />
        Track sessions
      </label>
      <p class="hint">Token use from Claude Code transcripts and session activity.</p>
    </section>
    {/if}

    {#if page === "about"}
    <section>
      {#if update}
        <p class="update banner" role="status">
          Cracker v{update.version} is available.
          <button class="link" onclick={() => openReleasePage().catch((e) => (error = String(e)))}
            >View release</button
          >
        </p>
      {/if}
      <label class="check">
        <input
          type="checkbox"
          checked={view.settings.checkForUpdates}
          onchange={(e) => {
            const v = e.currentTarget.checked;
            save((s) => (s.checkForUpdates = v));
          }}
        />
        Check for updates
      </label>
      <p class="hint">
        Once a day, asks GitHub for the latest release. Nothing is downloaded.
        <button class="text-link" onclick={() => openReleasePage().catch((e) => (error = String(e)))}
          >See releases</button
        >
      </p>
    </section>
    {#if release}
      <section class="changelog">
        <h2>
          What's new in v{release.version}{#if release.date}<span class="date">{release.date}</span>{/if}
        </h2>
        <ul>
          {#each release.notes as note, i (i)}<li>{note}</li>{/each}
        </ul>
      </section>
    {/if}
    {/if}
  {:else}
    <p class="hint">Loading…</p>
  {/if}
</div>

<style>
  :global(html) {
    color-scheme: dark; /* dark native controls (select, checkbox) */
  }
  /* Tabs stay put; only the page below them scrolls. */
  :global(html),
  :global(body) {
    height: 100%;
    background: var(--bg-opaque);
    overflow: hidden;
  }
  :global(body) {
    display: flex;
    flex-direction: column;
  }
  .tabs {
    flex-shrink: 0;
    display: flex;
    gap: 2px;
    padding: 8px 10px 0;
    border-bottom: 1px solid var(--track);
  }
  .tabs button {
    position: relative;
    flex: 1;
    padding: 6px 4px 7px;
    border: 0;
    border-radius: 6px 6px 0 0;
    background: none;
    color: var(--muted);
    font-size: 12px;
  }
  .tabs button:hover {
    color: var(--text);
    background: rgba(255, 255, 255, 0.06);
  }
  .tabs button.selected {
    color: var(--text);
    box-shadow: inset 0 -2px 0 var(--ok);
  }
  .tabs button:focus-visible {
    outline: 2px solid var(--ok);
    outline-offset: -2px;
  }
  /* Update available, on the About tab. */
  .dot {
    position: absolute;
    top: 5px;
    right: 6px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--warn);
  }
  input[type="checkbox"] {
    accent-color: var(--ok);
  }
  .page {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 16px 18px;
    display: flex;
    flex-direction: column;
    gap: 18px;
    font-size: 13px;
  }
  h2 {
    margin: 0 0 6px;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--muted);
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .changelog {
    padding-top: 12px;
    border-top: 1px solid var(--track);
  }
  .changelog ul {
    margin: 0;
    padding-left: 16px;
    color: var(--muted);
    font-size: 12px;
    line-height: 1.4;
  }
  .hint {
    margin: 0;
    color: var(--muted);
    font-size: 12px;
    line-height: 1.4;
  }
  code {
    font-size: 11px;
    background: var(--card);
    padding: 1px 4px;
    border-radius: 4px;
  }
  .account {
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--card);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .account.hidden .label {
    opacity: 0.55;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    color: var(--muted);
    min-width: 0;
  }
  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .badge {
    flex-shrink: 0;
    padding: 0 6px;
    border-radius: 8px;
    color: var(--warn);
    border: 1px solid currentColor;
  }
  .badge.muted {
    color: var(--muted);
  }
  input[type="text"],
  input[type="password"],
  input[type="number"],
  select {
    font: inherit;
    color: var(--text);
    background: rgba(255, 255, 255, 0.06);
    border: 1px solid var(--track);
    border-radius: 6px;
    padding: 4px 8px;
    user-select: text;
    -webkit-user-select: text;
  }
  input[type="text"] {
    flex: 1;
    min-width: 0;
  }
  /* Text fields and selects show focus with their border; checkboxes and
     the slider keep a visible ring. */
  input:not([type="checkbox"], [type="range"]):focus,
  select:focus {
    outline: none;
    border-color: var(--ok);
  }
  input[type="checkbox"]:focus-visible,
  input[type="range"]:focus-visible {
    outline: 2px solid var(--ok);
    outline-offset: 2px;
  }
  /* A segmented control sharing a row with a button (sound). */
  .row > :global(.segmented) {
    flex: 1;
    min-width: 0;
  }
  /* Title above a control that isn't a labelled field (e.g. a segmented row). */
  .group-label {
    margin-bottom: -4px;
    font-size: 12px;
    color: var(--text);
  }
  .select {
    appearance: none;
    -webkit-appearance: none;
    padding-right: 26px;
    background-image: linear-gradient(45deg, transparent 50%, var(--muted) 50%),
      linear-gradient(135deg, var(--muted) 50%, transparent 50%);
    background-position:
      calc(100% - 14px) 50%,
      calc(100% - 9px) 50%;
    background-size: 5px 5px;
    background-repeat: no-repeat;
    background-color: rgba(255, 255, 255, 0.06);
  }
  select option {
    background: var(--bg-opaque);
    color: var(--text);
  }
  button {
    font-size: 12px;
    padding: 4px 10px;
    border-radius: 6px;
    border: 1px solid var(--track);
    background: rgba(255, 255, 255, 0.06);
    cursor: pointer;
    flex-shrink: 0;
  }
  button:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.12);
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  button.small {
    padding: 2px 8px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }
  input.days {
    width: 6ch;
  }
  h3 {
    margin: 4px 0 0;
    font-size: 12px;
    font-weight: 600;
    color: var(--text);
  }
  .field > span:first-child {
    flex-shrink: 0;
  }
  .kv > span:first-child {
    width: 3.5em;
  }
  input[type="password"] {
    flex: 1;
    min-width: 0;
  }
  input[type="range"] {
    flex: 1;
    min-width: 0;
    accent-color: var(--ok);
  }
  input.pct {
    width: 5ch;
    padding: 2px 4px;
  }
  .muted {
    color: var(--muted);
  }
  table.events {
    border-collapse: collapse;
    font-size: 12px;
  }
  table.events th {
    font-weight: 500;
    color: var(--muted);
    padding: 0 8px 4px;
  }
  table.events td {
    padding: 3px 0;
  }
  table.events td.cell {
    text-align: center;
    padding: 3px 8px;
  }
  .field {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  /* A setting that doesn't apply right now (e.g. a delay with auto-minimise
     off): dim it with its hint, like a disabled button. */
  .field:has(select:disabled),
  .field:has(select:disabled) + .hint {
    opacity: 0.5;
  }
  select:disabled {
    cursor: default;
  }
  .error {
    margin: 0;
    color: var(--crit);
    font-size: 12px;
  }
  .banner {
    margin-bottom: 12px;
    padding: 6px 10px;
    border-radius: 6px;
  }
  /* Errors float over the page at the top of the window. */
  .toast {
    position: fixed;
    top: 44px; /* just under the tabs */
    left: 12px;
    right: 12px;
    z-index: 10;
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 8px 8px 8px 12px;
    border-radius: 8px;
    border: 1px solid color-mix(in srgb, var(--crit) 50%, transparent);
    background: color-mix(in srgb, var(--crit) 18%, var(--bg-opaque));
    box-shadow: 0 4px 16px rgba(0, 0, 0, 0.45);
    color: var(--text);
    font-size: 12px;
    line-height: 1.4;
  }
  .toast span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  button.icon-button {
    display: grid;
    place-items: center;
    padding: 2px;
    border: 0;
    background: none;
    color: var(--muted);
  }
  button.icon-button:hover {
    color: var(--text);
  }
  .update {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    background: color-mix(in srgb, var(--warn) 15%, var(--bg-opaque));
  }
  .link {
    margin-left: auto;
  }
  /* A button that reads as a link inside hint text. */
  button.text-link {
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    color: inherit;
    text-decoration: underline;
  }
  button.text-link:hover {
    background: none;
    color: var(--text);
  }
  .date {
    margin-left: 8px;
    font-weight: 400;
    color: var(--muted);
  }
</style>
