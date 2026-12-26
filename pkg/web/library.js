"use strict";
customElements.define("movie-library", class extends HTMLElement {
  connectedCallback() {
    this.replaceChildren(document.getElementById("content").content.cloneNode(true));
    this.timer = mount(this);
  }
  disconnectedCallback() { clearInterval(this.timer); }
});

function mount(root) {
  const byId = id => root.querySelector(`#${id}`);
  const params = new URLSearchParams(location.search);
  const buttonStyle = "rounded-lg font-medium px-3 py-1.5 text-sm pointer-coarse:min-h-11 ";
  const secondary = buttonStyle + "text-ink inset-ring inset-ring-white/15 hover:bg-white/10";
  byId("keep").className = buttonStyle + "bg-ink text-paper hover:bg-white";
  byId("both").className = secondary;
  const bytes = n => n >= 2 ** 30 ? `${(n / 2 ** 30).toFixed(2)} GiB` : `${(n / 2 ** 20).toFixed(1)} MiB`;
  const notice = text => { byId("status").textContent = text; };
  async function api(path, body) {
    const result = await fetch("/api/" + path, body ? {
      method: "POST", headers: {"Content-Type":"application/json"}, body:JSON.stringify(body)
    } : {});
    if (result.status === 401) location.replace("/login");
    const last = JSON.parse((await result.text()).trim().split("\n").pop());
    if (!result.ok || last.error) throw Error(last.error?.message || "Request failed.");
    return last.play || last;
  }
  let busy = false;
  async function act(run) {
    if (busy) return;
    busy = true;
    notice("Working…");
    try { await run(); notice(""); } catch (error) { notice(error.message); }
    finally { busy = false; await refresh(); }
  }
  async function request(intent) {
    const video = params.get("video");
    const play = video ? await api("title/play", {video, intent}) :
      await api("play", {ref:params.get("ref"), intent});
    history.replaceState(null, "", "/library");
    byId("request").hidden = true;
    if (intent === "both") location.assign(`/watch/${play.id}?file=${play.video.index}`);
  }
  byId("request").hidden = !params.has("ref") && !params.has("video");
  byId("keep").onclick = () => act(() => request("library"));
  byId("both").onclick = () => act(() => request("both"));
  function row(entry, ready) {
    const {id, file, size, verified, name, intent} = entry;
    const li = document.createElement("li");
    li.className = "flex flex-wrap items-center gap-2 py-4";
    const info = document.createElement("div");
    info.className = "min-w-0 w-full";
    info.style.overflowWrap = "anywhere";
    const link = document.createElement("a");
    link.className = "text-action hover:text-ink";
    link.href = `/watch/${encodeURIComponent(id)}?file=${file}`;
    link.textContent = name;
    const status = document.createElement("small");
    status.className = "block text-sm text-soft";
    status.textContent = `${entry.stage} · ${bytes(verified)} / ${bytes(size)}`;
    info.append(link, status);
    if (entry.error) status.textContent += ` · ${entry.error}`;
    if (entry.stage === "available" && entry.url) {
      const tv = document.createElement("a");
      tv.className = "text-sm text-action hover:text-ink";
      tv.href = entry.url;
      tv.rel = "noreferrer";
      tv.textContent = "Open in Jellyfin";
      info.append(tv);
    }
    li.append(info);
    const button = (label, handler) => {
      const b = document.createElement("button");
      b.className = secondary;
      b.textContent = label;
      b.onclick = () => act(handler);
      li.append(b);
    };
    if (intent === "stream") button("Download", () => api("play", {ref:id, file, intent:"library"}));
    if (entry.error || entry.stage === "scanning") button("Retry", () => api("requests/retry", {id,file}));
    if (entry.stage === "available" && ready.length > 1) {
      const choice = document.createElement("select");
      choice.className = secondary + " min-w-0 max-w-full";
      choice.setAttribute("aria-label", "Replacement for " + name);
      choice.append(new Option("Select downloaded replacement", ""));
      for (const [i, other] of ready.entries()) {
        if (other !== entry) choice.append(new Option(`${other.name} · ${other.id.slice(0,8)}`, i));
      }
      li.append(choice);
      button("Replace", () => {
        const next = ready[choice.value];
        if (!next) throw Error("Select a replacement that is ready in Jellyfin.");
        if (confirm(`Keep ${next.name} and remove ${name} from your library?`)) {
          return api("requests/cancel", {id, file, replacement:next.id, index:next.file});
        }
      });
    }
    button(verified < size ? "Cancel" : "Remove", () => {
      if (intent === "stream" || confirm(`Remove ${name} from your library?`)) return api("requests/cancel", {id, file});
    });
    return li;
  }
  let previous = "";
  let generation = 0;
  async function refresh() {
    const current = ++generation;
    try {
      const requests = await api("requests");
      const fingerprint = JSON.stringify(requests);
      if (current !== generation || fingerprint === previous) return;
      previous = fingerprint;
      const kept = requests.filter(r => r.intent !== "stream");
      byId("usage").textContent = kept.length ? `${kept.length} movies · ${bytes(kept.reduce((n,r) => n+r.size, 0))}` : "No movies downloaded yet.";
      const ready = kept.filter(r => r.stage === "available");
      byId("library").replaceChildren(...kept.map(r => row(r, ready)));
      byId("streams").replaceChildren(...requests.filter(r => r.intent === "stream").map(r => row(r, [])));
    } catch (error) { notice(error.message); }
  }
  refresh();
  return setInterval(() => { if (!busy && !document.hidden) refresh(); }, 4000);
}
