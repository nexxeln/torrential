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
  const response = await fetch("/api/auth/" + path, body ? {
    method: "POST", headers: {"Content-Type": "application/json"}, body: JSON.stringify(body)
  } : {});
  if (response.status === 401 && !login) location.replace("/login");
  if (response.status === 429) throw Error("Too many attempts. Wait a minute and try again.");
  const data = await response.json().catch(() => null);
  if (!response.ok || !data) throw Error(data?.error?.message || "Request failed. Please try again.");
  return data;
}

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
  api("me").then(user => {
    byId("name").textContent = user.username;
    byId("role").textContent = user.role === "admin" ? "Administrator" : "Member";
    byId("account").hidden = byId("logout").hidden = false;
    return sessions();
  }).catch(error => notice(error.message));
}
window.addEventListener("pageshow", event => { if (event.persisted) location.reload(); });
