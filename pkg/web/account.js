"use strict";
const byId = id => document.getElementById(id);
const login = location.pathname === "/login";
const changes = new BroadcastChannel("drewh-account");
changes.onmessage = () => location.reload();
function switched() {
  changes.postMessage("changed");
  try {
    for (const key of Object.keys(localStorage)) {
      if (key.startsWith("drewh:") || key.startsWith("torrential:")) localStorage.removeItem(key);
    }
  } catch { /* Storage is disabled. */ }
}
const notice = message => { byId("status").textContent = message; };

async function api(path, body) {
  const response = await fetch(path.startsWith("/") ? path : "/api/auth/" + path, body ? {
    method: "POST", headers: {"Content-Type": "application/json"}, body: JSON.stringify(body)
  } : {});
  if (response.status === 401 && !login) location.replace("/login");
  if (response.status === 429) throw Error("Too many attempts. Wait a minute and try again.");
  const data = await response.json().catch(() => null);
  if (!response.ok || !data) throw Error(data?.error?.message || "Request failed. Please try again.");
  return data;
}

function bytes(n) {
  const power = Math.min(4, Math.floor(Math.log(Math.max(1, n)) / Math.log(1024)));
  return `${+(n / 1024 ** power).toFixed(2)} ${["B","KiB","MiB","GiB","TiB"][power]}`;
}
function usageText(u) {
  return `${bytes(u.logical)} of ${bytes(u.quota)} used, including pending downloads` +
    (u.downloads ? "" : " · Library downloads disabled");
}
function capacity(u) {
  byId("usage").textContent = usageText(u);
  byId("capacity").value = u.quota ? u.logical / u.quota : 1;
}
function dashboard(info) {
  const line = (text, warning) => {
    const p = document.createElement("p");
    p.textContent = text;
    if (warning) p.className = "warning";
    return p;
  };
  byId("resources").replaceChildren(
    line(`${bytes(info.physical)} imported media · ${bytes(info.pending)} pending`),
    line(`${bytes(info.free)} free of ${bytes(info.total)} · ${bytes(info.reserve)} reserve`,
      info.free < info.pending + info.reserve),
    line(`${info.active}/${info.limits.downloads} downloading · ${info.queued} queued · ${bytes(info.rate)}/s`),
    line(`${info.streams}/${info.limits.streams} web streams · ${info.converting} conversions`),
    line(`${info.failed} failed imports`, info.failed > 0));
}
function limitsForm(member, u) {
  const details = document.createElement("details");
  details.innerHTML = `<summary>Download limits</summary><form>
    <label>Quota (GiB)<input name="quota" type="number" required min="0" step="any"></label>
    <label><input type="checkbox" name="allowed">Allow library downloads</label>
    <button>Save limits</button><button type="button">Use server defaults</button></form>`;
  const form = details.querySelector("form");
  form.elements.quota.value = u.quota / 2 ** 30;
  form.elements.allowed.checked = u.downloads;
  form.onsubmit = e => {
    e.preventDefault();
    action(e.submitter, () => manage({action:"limits", id:member.id,
      quota: Math.round(form.elements.quota.valueAsNumber * 2 ** 30), downloads:form.elements.allowed.checked}));
  };
  form.lastElementChild.onclick = e => action(e.target, () => manage({action:"defaults", id:member.id}));
  return details;
}
byId("refresh").onclick = e => action(e.target, () => manage());

async function manage(body) {
  let result;
  try { result = await api("/api/admin/users", body); }
  catch (error) {
    if (body) await manage();
    throw error;
  }
  byId("health").textContent = result.health;
  const info = await api("/api/usage");
  dashboard(info);
  byId("members").replaceChildren(...result.users.map(member => {
    const row = document.createElement("li");
    const label = document.createElement("strong");
    label.textContent = member.username;
    const detail = document.createElement("small");
    detail.textContent = [member.role, member.stage, member.enabled ? "enabled" : "inactive",
      `${member.sessions} sessions`].join(" · ");
    row.append(label, detail);
    const u = info.users.find(entry => entry.username === member.username);
    if (u) {
      const usage = document.createElement("small");
      usage.textContent = `${usageText(u)} · ${u.streams} streams · ${u.requests} requests`;
      row.append(usage);
      if (member.role === "admin") capacity(u);
      else if (member.stage === "ready") row.append(limitsForm(member, u));
    }
    const control = (title, operation, input) => {
      const button = document.createElement("button");
      button.textContent = title;
      const run = () => action(button, async () => {
        const body = {action: operation, id: member.id};
        if (input) body[input.name] = input.value;
        await manage(body);
        notice(`${member.username}: ${title} completed.`);
      });
      if (!input) { button.onclick = run; row.append(button); return; }
      const details = document.createElement("details");
      const summary = document.createElement("summary");
      summary.textContent = title;
      const form = document.createElement("form");
      form.append(input, button);
      form.onsubmit = event => { event.preventDefault(); run(); };
      details.append(summary, form);
      row.append(details);
    };
    const password = () => {
      const input = document.createElement("input");
      Object.assign(input, {name:"password", type:"password", required:true,
        minLength:12, autocomplete:"new-password", placeholder:"New password"});
      return input;
    };
    if (member.stage !== "deleting") {
      control("Repair libraries", "repair", member.remote ? null : password());
      if (member.role !== "admin" && member.remote) {
        const preview = document.createElement("button");
        preview.textContent = "Preview deletion";
        preview.onclick = () => action(preview, async () => {
          const info = await api("/api/admin/cleanup?id=" + encodeURIComponent(member.id));
          notice(`${info.username}: ${info.requests} requests and ${info.links} library files would be removed. ` +
            `${info.shared} shared jobs would remain. ${info.pending} files await cleanup across the server.`);
        });
        row.append(preview);
        control(member.enabled ? "Disable" : "Enable", member.enabled ? "disable" : "enable");
        control("Revoke sessions", "revoke");
        control("Reset password", "password", password());
      }
    }
    if (member.role !== "admin" && !member.enabled) {
      const confirm = document.createElement("input");
      Object.assign(confirm, {name:"username", required:true, placeholder:"Type username to permanently delete"});
      control("Delete account and private libraries", "delete", confirm);
    }
    return row;
  }));
}

byId("create").onsubmit = event => {
  event.preventDefault();
  const form = event.currentTarget;
  action(form.querySelector("button"), async () => {
    const values = Object.fromEntries(new FormData(form));
    form.reset();
    await manage({action:"create", ...values});
    notice(`${values.username} can now sign in.`);
  });
};

async function action(button, run) {
  button.disabled = true;
  notice("");
  try { await run(); }
  catch (error) { notice(error.message); }
  finally { button.disabled = false; }
}

async function sessions() {
  const list = await api("sessions");
  byId("sessions").replaceChildren(...list.map(session => {
    const row = document.createElement("li");
    const label = document.createElement("div");
    label.textContent = session.current ? "This browser" : "Session " + session.id.slice(0, 8);
    const date = document.createElement("small");
    date.textContent = "Started " + new Date(session.created * 1000).toLocaleString();
    label.append(date);
    row.append(label);
    if (!session.current) {
      const button = document.createElement("button");
      button.textContent = "Revoke";
      button.onclick = () => action(button, async () => {
        await api("sessions/revoke", {id: session.id});
        await sessions();
      });
      row.append(button);
    }
    return row;
  }));
}

byId("signin").onsubmit = event => {
  event.preventDefault();
  const form = event.currentTarget;
  action(form.querySelector("button"), async () => {
    await api("login", Object.fromEntries(new FormData(form)));
    switched();
    location.replace("/");
  });
};
byId("change").onsubmit = event => {
  event.preventDefault();
  const form = event.currentTarget;
  action(form.querySelector("button"), async () => {
    const {current, next, confirm} = Object.fromEntries(new FormData(form));
    if (next !== confirm) throw Error("New passwords do not match.");
    await api("password", {current, next});
    form.reset();
    await sessions();
    notice("Password changed. Other Drewh Movies sessions signed out.");
  });
};
byId("logout").onclick = () => action(byId("logout"), async () => {
  await api("logout", {});
  switched();
  location.replace("/login");
});
if (login) {
  byId("login").hidden = false;
} else {
  document.title = "Account · Drewh Movies";
  // The shared login page cannot request authenticated app assets.
  const styles = document.createElement("link");
  styles.rel = "stylesheet";
  styles.href = "/assets/app.css";
  document.head.append(styles);
  document.body.className = "account-page font-sans antialiased";
  document.querySelector("main").className = "mx-auto flex min-h-dvh max-w-4xl flex-col px-page pb-16";
  for (const link of byId("navigation").children) {
    link.className = "rounded-lg px-2.5 py-1.5 text-sm font-medium text-soft hover:bg-white/5 hover:text-ink aria-[current=page]:text-ink pointer-coarse:py-3";
  }
  api("me").then(user => {
    byId("name").textContent = user.username;
    byId("role").textContent = user.role === "admin" ? "Administrator" : "Member";
    byId("account").hidden = byId("navigation").hidden = false;
    if (user.role === "admin") {
      byId("admin").hidden = false;
      manage().catch(error => notice(error.message));
    } else api("/api/usage").then(capacity).catch(error => notice(error.message));
    return sessions();
  }).catch(error => notice(error.message));
}
window.addEventListener("pageshow", event => { if (event.persisted) location.reload(); });
