// form.js for esp32multical21

const TOKEN_KEY = "esp32multical21.token";
const PAGES = {"/": "overview", "/meters": "meters", "/settings": "settings", "/maintenance": "maintenance", "/live-log": "log"};
/** Stands for a password that the device has and the page has not. */
const STAND_IN = "••••••••";
const el = (id) => document.getElementById(id);
const forms = document.forms;
// Kept until this browser tab closes, so that a reload stays unlocked.
let token = sessionStorage.getItem(TOKEN_KEY) ?? "";
let status;
let settingsLoaded = false;
let loadingSettings;
let noticeTimer;
let liveLog;
/** The broker that the saved MQTT password is for. */
let savedBroker = "";

class ApiError extends Error {
    constructor(status, message) {
        super(message);
        this.status = status;
    }
}

async function api(path, {credential = token, ...options} = {}) {
    const headers = {...options.headers};
    if (credential) headers.Authorization = `Bearer ${credential}`;
    const response = await fetch(path, {cache: "no-store", ...options, headers});
    const reply = await response.json().catch(() => ({}));
    if (!response.ok) throw new ApiError(response.status, reply.message || `Request failed (${response.status})`);
    return reply;
}

/** For messages that belong to no form. */
function notify(message) {
    el("notice").textContent = message;
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => { el("notice").textContent = ""; }, 7000);
}

function setStatus(form, kind, message) {
    let status = form.querySelector(".form-status");
    if (!status) {
        status = document.createElement("div");
        status.setAttribute("role", "status");
        form.append(status);
    }
    status.className = `form-status is-${kind}`;
    status.textContent = message;
}

/** Runs `action` when the form is submitted. It returns the message to show, or nothing if the user cancelled. */
function onSubmit(name, busy, action) {
    const form = forms[name];
    form.addEventListener("submit", async (event) => {
        event.preventDefault();
        const button = form.querySelector("button[type='submit']");
        button.disabled = true;
        setStatus(form, "busy", busy);
        try {
            setStatus(form, "ok", await action(form) ?? "Cancelled");
        } catch (error) {
            setStatus(form, "error", error.message);
            if (error.status === 401) {
                lockSession();
                await refreshStatus();
                el("token").focus();
            }
        } finally {
            button.disabled = false;
        }
    });
}

function setToken(value) {
    token = value;
    if (token) sessionStorage.setItem(TOKEN_KEY, token);
    else sessionStorage.removeItem(TOKEN_KEY);
}

function setEye(input, open) {
    input.type = open ? "text" : "password";
    const button = input.nextElementSibling;
    button.setAttribute("aria-pressed", open);
    button.title = open ? "Hide" : "Show";
}

/** Shows dots for a secret that is saved. It is fetched only when the eye is pressed, as the connection is not encrypted. */
function showStored(input, saved) {
    input.value = saved ? STAND_IN : "";
    // Until it is edited, the field is not sent.
    input.dataset.stored = saved ? "yes" : "";
    input.dataset.saved = saved ? "yes" : "";
    setEye(input, false);
}

async function pressEye(input) {
    const open = input.type === "password";
    if (open && input.dataset.stored && input.value === STAND_IN) {
        const secrets = await api("/conf/secrets");
        // Unless something was typed, or the page locked, meanwhile.
        if (input.value !== STAND_IN) return;
        input.value = secrets[input.name];
    }
    // Back to dots, so that what is typed next does not end up after a password out of sight.
    if (!open && input.dataset.stored) showStored(input, true);
    else setEye(input, open);
}

function addEyes() {
    for (const input of document.querySelectorAll("[data-secret]")) {
        const box = document.createElement("span");
        box.className = "secret";
        input.before(box);
        box.append(input, el("eye").content.cloneNode(true));
        box.querySelector("button").addEventListener("click", () => pressEye(input).catch((error) => notify(error.message)));
        // The first key replaces the dots as a whole.
        input.addEventListener("beforeinput", () => {
            if (input.dataset.stored && input.value === STAND_IN) input.value = "";
            input.dataset.stored = "";
        });
        input.addEventListener("input", () => { input.dataset.stored = ""; });
        // An empty field keeps the saved secret, so it shows that there is one. An optional secret is erased instead.
        input.addEventListener("blur", () => {
            if (input.dataset.saved && !input.value && !("optional" in input.dataset)) showStored(input, true);
        });
    }
}

const brokerHost = (url) => url.trim().replace(/^.*?:\/\//, "").replace(/[/?#].*$/, "").replace(/^.*@/, "").replace(/:\d*$/, "").toLowerCase();

/** The device never sends the password of one broker to another, so it is not shown for another either. */
function followBroker() {
    const input = el("mqtt_password");
    const moved = brokerHost(el("mqtt_url").value) !== brokerHost(savedBroker);
    if (moved && input.dataset.stored) {
        showStored(input, false);
        input.dataset.moved = "yes";
    } else if (!moved && input.dataset.moved) {
        input.dataset.moved = "";
        if (!input.value) showStored(input, true);
    }
}

function showVerify() {
    el("verify-off").hidden = el("mqtt_verify").checked || !/^(mqtts|wss):/i.test(el("mqtt_url").value.trim());
}

function clearSettings() {
    settingsLoaded = false;
    forms.settings.reset();
    for (const input of forms.settings.querySelectorAll("[data-secret]")) showStored(input, false);
    forms.settings.querySelector("fieldset").disabled = true;
}

function lockSession() {
    liveLog?.abort();
    setToken("");
    if (status) status.admin = false;
    clearSettings();
    el("meter-cards").replaceChildren();
    el("log-lines").textContent = "";
    forms.login.querySelector(".form-status")?.remove();
    showAccess();
}

/** In the setup network the settings are open until an admin token is set, but nothing else is. */
function mayOpen(page) {
    return page === "overview" || Boolean(status?.admin && (status.admin_token_set || page === "settings"));
}

function showAccess() {
    const admin = Boolean(status?.admin);
    const hasToken = Boolean(status?.admin_token_set);
    el("login").hidden = !hasToken || admin;
    el("lock").hidden = !hasToken || !admin;
    el("no-token").hidden = !status || hasToken || admin;
    el("token-keep").hidden = !hasToken;
    el("admin_token").required = !hasToken;
    el("access").hidden = !status;
    el("access").textContent = hasToken ? (admin ? "Admin" : "Locked") : "No admin token set";
    el("access").dataset.state = !hasToken ? "warn" : admin ? "on" : "off";
    for (const link of document.querySelectorAll(".tabs a")) link.hidden = !mayOpen(PAGES[link.pathname]);
    showPage();
}

/** Shows the page at the address. Without access to it that is the overview, and the page follows once unlocked. */
function showPage() {
    const wanted = PAGES[location.pathname] ?? "overview";
    const page = mayOpen(wanted) ? wanted : "overview";
    for (const section of document.querySelectorAll("main > .page")) section.hidden = section.id !== page;
    for (const link of document.querySelectorAll(".tabs a")) {
        if (PAGES[link.pathname] === page) link.setAttribute("aria-current", "page");
        else link.removeAttribute("aria-current");
    }
    el("locked").hidden = page === wanted || !status?.admin_token_set;
}

function loadCurrentPage() {
    showPage();
    loadSettingsIfVisible();
    updateMeters();
}

function loadSettingsIfVisible() {
    if (location.pathname === "/settings" && status?.admin && !status.updating && !settingsLoaded && !loadingSettings) {
        loadingSettings = loadSettings().finally(() => { loadingSettings = null; });
    }
}

function element(tag, className, ...children) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    node.append(...children);
    return node;
}

function formatDuration(seconds) {
    const [days, hours, minutes] = [seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60].map(Math.floor);
    if (days) return `${days} d ${hours} h`;
    if (hours) return `${hours} h ${minutes} min`;
    return minutes ? `${minutes} min` : `${seconds} s`;
}

function formatAge(seconds) {
    if (seconds < 60) return `${seconds} s ago`;
    if (seconds < 3600) return `${Math.floor(seconds / 60)} min ago`;
    return `${Math.floor(seconds / 3600)} h ago`;
}

function showFacts(id, rows) {
    el(id).replaceChildren(...Object.entries(rows).flatMap(([name, value]) => {
        const [term, text] = [document.createElement("dt"), document.createElement("dd")];
        term.textContent = name;
        text.textContent = value;
        return [term, text];
    }));
}

function showStatus(next) {
    const wasAdmin = status?.admin;
    status = next;
    if (token && !status.admin) notify("The admin token was not accepted");
    if ((token || wasAdmin) && !status.admin) lockSession();
    // The first visit in the setup network is for the settings.
    if (!wasAdmin && status.admin && !status.admin_token_set && location.pathname === "/") {
        history.replaceState(null, "", "/settings");
    }
    const mode = el("mode");
    mode.textContent = status.updating ? "Updating" : status.setup ? "Setup network" : "Online";
    mode.dataset.state = status.updating || status.setup ? "warn" : "on";
    el("device").textContent = `${status.device} · v${status.firmware}`;
    const kb = (bytes) => `${Math.round(bytes / 1024)} KiB`;
    showFacts("status", {
        "Wi-Fi signal": status.wifi_rssi_dbm == null ? "–" : `${status.wifi_rssi_dbm} dBm`,
        "Meter signal": status.wmbus
            ? `${status.wmbus.rssi_dbm.toFixed(1)} dBm, ${formatAge(status.wmbus.age_s)}`
            : "Not heard yet",
        MQTT: !status.mqtt_enabled ? "Off" : (status.mqtt_online ? "Connected" : "Not connected")
            + (!status.mqtt_tls ? "" : status.mqtt_verified ? " · TLS" : " · TLS, certificate not checked"),
        Hardware: status.hardware,
        Firmware: status.firmware,
        "Active OTA slot": status.ota_slot,
        "OTA signature": status.signed_updates_only ? "Required" : "Not required",
        Uptime: formatDuration(status.uptime_s),
        "Free memory": `${kb(status.heap_free)} · lowest ${kb(status.heap_low_water)}`,
    });
    el("status-error").hidden = true;
    showAccess();
    loadSettingsIfVisible();
    if (!wasAdmin) updateMeters();
}

async function refreshStatus() {
    const credential = token;
    try {
        const next = await api("/status", {credential, signal: AbortSignal.timeout(4000)});
        if (credential === token) showStatus(next);
    } catch (_error) {
        el("mode").textContent = "Not answering";
        el("mode").dataset.state = "bad";
        el("status-error").textContent = "The device does not answer";
        el("status-error").hidden = false;
    }
}

/** Alarms first, so that one cannot be missed. */
function alarms(reading) {
    const names = {leak: "Leak", burst: "Burst", dry: "Dry", reverse_flow: "Reverse flow"};
    const active = Object.keys(names).filter((field) => reading[field]).map((field) => names[field]);
    const code = `(0x${reading.info_codes.toString(16).padStart(4, "0")})`;
    return active.length ? element("span", "", element("strong", "alarm", active.join(", ")), ` ${code}`) : `None ${code}`;
}

function values(reading, withTotal) {
    const rows = {
        ...(withTotal && {Total: `${reading.total_m3.toFixed(3)} m³`}),
        "This month": `${reading.total_l - reading.month_start_l} l`,
        "At month start": `${reading.month_start_m3.toFixed(3)} m³`,
        Water: `${reading.flow_temp} °C`,
        Surroundings: `${reading.ambient_temp} °C`,
        Alarms: alarms(reading),
    };
    return element("dl", "values", ...Object.entries(rows).map(([name, value]) =>
        element("div", "", element("dt", "", name), element("dd", "", value))));
}

async function updateReading() {
    const node = el("meter");
    try {
        const reading = await api("/meter");
        if (reading.total_m3 === undefined) {
            node.replaceChildren(element("p", "hint", "No reading yet. Meters usually send one every minute or two."));
            return;
        }
        node.replaceChildren(
            element("p", "reading", reading.total_m3.toFixed(3), element("small", "", " m³")),
            element("p", "hint", `Received ${new Date(reading.timestamp * 1000).toLocaleString()}`),
            values(reading, false));
    } catch (_error) {
        node.replaceChildren(element("p", "hint", "The reading is not available right now."));
    }
}

function createCard(id, own) {
    const card = element("article", own ? "panel meter-card own" : "panel meter-card");
    card.dataset.id = id;
    const heading = element("h2", "", id);
    if (own) {
        card.append(element("header", "", heading, element("span", "badge", "Your meter")));
    } else {
        const use = element("button", "", "Use this");
        use.type = "button";
        use.setAttribute("aria-label", `Use meter ${id}`);
        use.addEventListener("click", () => selectMeter(id));
        card.append(element("header", "", heading, use));
    }
    card.append(element("div", "card-body"));
    return card;
}

// The card itself stays in place, so that focus and running animations survive an update.
function updateCard(card, meter, reading) {
    const body = card.querySelector(".card-body");
    if (!meter) {
        body.replaceChildren(element("p", "", "Not heard yet"));
        return;
    }
    const isNew = card.dataset.packets !== String(meter.packets);
    const wasHeard = card.dataset.packets !== undefined;
    if (isNew) {
        card.dataset.packets = meter.packets;
        card.dataset.heardAt = new Date(Date.now() - meter.age_s * 1000).toLocaleString();
    }
    const model = meter.multical21 ? "Multical 21" : meter.manufacturer;
    const signal = document.createElement("meter");
    Object.assign(signal, {min: -110, max: -50, low: -95, high: -80, optimum: -50, value: meter.rssi_dbm});
    signal.setAttribute("aria-hidden", "true");
    body.replaceChildren(
        element("p", "", `${model}, ${meter.medium}`),
        element("div", "signal", signal, element("strong", "", `${meter.rssi_dbm.toFixed(1)} dBm`)),
        element("p", "", `Last heard ${card.dataset.heardAt}`),
        element("p", "", `${formatAge(meter.age_s)}, ${meter.packets} packet${meter.packets === 1 ? "" : "s"}`));
    if (reading) body.append(values(reading, true));

    if (isNew && wasHeard) {
        card.classList.remove("received");
        void card.offsetWidth; // Restart the animation.
        card.classList.add("received");
    }
}

async function updateMeters() {
    if (el("meters").hidden || document.hidden) return;
    const credential = token;
    const note = el("meters-note");
    const list = el("meter-cards");
    try {
        const {setup, own_id, reading, meters} = await api("/nearby");
        if (credential !== token) return;
        const heard = new Map(meters.map((meter) => [meter.id, meter]));
        const ids = [...heard.keys()].filter((id) => id !== own_id);
        if (own_id && !setup) ids.unshift(own_id);
        for (const card of [...list.children]) {
            if (!ids.includes(card.dataset.id)) card.remove();
        }
        for (const id of ids) {
            let card = [...list.children].find((node) => node.dataset.id === id);
            if (!card) {
                card = createCard(id, id === own_id);
                list.append(card);
            }
            updateCard(card, heard.get(id), id === own_id ? reading : null);
        }
        const others = ids.length - (own_id ? 1 : 0);
        if (setup) note.textContent = "The radio is off in setup mode.";
        else if (others > 0) note.textContent = `${others} other meter${others === 1 ? "" : "s"} heard since the device started.`;
        else note.textContent = "Listening… Other meters appear here when they are heard. This can take a few minutes.";
    } catch (error) {
        note.textContent = error.message;
    }
}

async function selectMeter(id) {
    history.pushState(null, "", "/settings");
    window.scrollTo(0, 0);
    loadCurrentPage();
    await loadingSettings;
    if (!settingsLoaded) return;
    el("meter_id").value = id;
    el("meter_key").focus();
    setStatus(forms.settings, "busy", `Meter ${id} is chosen but not saved yet. Enter its key and save.`);
    notify(`Meter ${id} is chosen. Enter its key and save.`);
}

const settingFields = () => [...forms.settings.elements].filter((field) => field.name);

async function loadSettings() {
    const credential = token;
    try {
        const reply = await api("/conf", {credential});
        const settings = reply.config;
        if (credential !== token || !status?.admin) return;
        for (const field of settingFields()) {
            if (field.type === "checkbox") field.checked = settings[field.name];
            else field.value = settings[field.name] ?? "";
        }
        el("wifi_open").checked = false;
        showStored(el("wifi_pass"), reply.wifi_password_set);
        showStored(el("meter_key"), reply.meter_key_set);
        // Always empty: the device has only a hash of the token, and this field is for a new one.
        showStored(el("admin_token"), false);
        savedBroker = settings.mqtt_url;
        el("mqtt_password").dataset.moved = "";
        showStored(el("mqtt_password"), reply.mqtt_password_set);
        showVerify();
        el("mqtt-details").open = Boolean(settings.mqtt_ca);
        el("network-details").open = settings.wifi_wpa2ent || !settings.v4dhcp;
        forms.settings.querySelector("fieldset").disabled = false;
        settingsLoaded = true;
        forms.settings.querySelector(".form-status")?.remove();
    } catch (error) {
        if (credential !== token) return;
        if (error.status === 401) lockSession();
        else setStatus(forms.settings, "error", error.message);
    }
}

function readSettings() {
    const settings = {};
    for (const field of settingFields()) {
        if (field.type === "checkbox") settings[field.name] = field.checked;
        else if (field.type === "number") settings[field.name] = Number(field.value);
        // Only a new secret is sent, and an empty one keeps what is saved. The eye changes the type of the field, so the
        // type does not tell which ones are secret.
        else settings[field.name] = field.dataset.stored ? "" : field.value;
    }
    const erased = (id) => !el(id).dataset.stored && !el(id).value;
    settings.clear_wifi_pass = el("wifi_open").checked;
    settings.clear_mqtt_password = erased("mqtt_password");
    settings.clear_meter_key = erased("meter_key");
    return settings;
}

async function showLog() {
    if (liveLog) {
        liveLog.abort();
        return;
    }
    const controller = new AbortController();
    liveLog = controller;
    const button = el("show-log");
    const status = el("log-status");
    const output = el("log-lines");
    button.textContent = "Stop live log";
    status.hidden = false;
    status.textContent = "Connecting…";
    output.hidden = false;
    output.textContent = "";
    try {
        const response = await fetch("/log/live", {
            headers: {Authorization: `Bearer ${token}`}, cache: "no-store", signal: controller.signal,
        });
        if (!response.ok) {
            const error = await response.json();
            throw new Error(error.message || `Live log unavailable (${response.status})`);
        }
        if (!response.body) throw new Error("This browser cannot read the live log stream");
        status.textContent = "Live log connected";
        const reader = response.body.getReader();
        const decoder = new TextDecoder();
        try {
            while (true) {
                const {done, value} = await reader.read();
                const text = decoder.decode(value, {stream: !done});
                const following = output.scrollHeight - output.scrollTop - output.clientHeight < 16;
                output.textContent = (output.textContent + text).slice(-24576);
                if (following) output.scrollTop = output.scrollHeight;
                if (done) break;
            }
        } finally {
            reader.releaseLock();
        }
        status.textContent = "Live log disconnected";
    } catch (error) {
        status.textContent = controller.signal.aborted ? "Live log stopped" : error.message;
    } finally {
        liveLog = null;
        button.textContent = "Start live log";
    }
}

onSubmit("login", "Checking…", async () => {
    const candidate = el("token").value.trim();
    const next = await api("/status", {credential: candidate, signal: AbortSignal.timeout(4000)});
    if (!next.admin) throw new Error("The admin token is not valid");
    setToken(candidate);
    showStored(el("token"), false);
    showStatus(next);
    return "Unlocked";
});

onSubmit("settings", "Saving…", async () => {
    const settings = readSettings();
    const reply = await api("/conf", {
        method: "POST", headers: {"Content-Type": "application/json"}, body: JSON.stringify(settings),
    });
    if (settings.admin_token) setToken(settings.admin_token);
    showStored(el("admin_token"), false);
    savedBroker = settings.mqtt_url;
    el("mqtt_password").dataset.moved = "";
    for (const name of ["wifi_pass", "mqtt_password", "meter_key"]) {
        const saved = settings[name] || el(name).dataset.saved;
        showStored(el(name), saved && !settings[`clear_${name}`]);
    }
    return `${reply.message}. Reload this page in a moment. The device may have another address.`;
});

onSubmit("firmware", "Updating the firmware…", async () => {
    const file = el("image").files[0];
    const url = el("url").value.trim();
    if (!file && !url) throw new Error("Choose a firmware file or enter a URL");
    const insecure = el("insecure").checked;
    const warning = !file && insecure && /^https:/i.test(url)
        ? "WARNING: The server's certificate is not checked, so the device cannot tell who sends the firmware.\n\n"
        : "";
    if (!confirm(`${warning}Update the firmware from ${file ? file.name : url} and restart the device?`)) return null;
    const reply = await api(file ? "/fw/upload" : "/fw", {
        method: "POST", body: file ?? new URLSearchParams({url, ca_pem: el("ca_pem").value.trim(), insecure}),
    });
    return reply.message;
});

onSubmit("factory-reset", "Erasing…", async () => {
    if (!confirm("Erase the device settings and restart?")) return null;
    const reply = await api("/reset_conf", {method: "POST"});
    return reply.message;
});

el("lock").addEventListener("click", () => {
    lockSession();
    el("token").focus();
});
el("show-log").addEventListener("click", showLog);

for (const link of document.querySelectorAll("[data-page-link]")) {
    link.addEventListener("click", (event) => {
        if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        if (link.href !== location.href) history.pushState(null, "", link.href);
        window.scrollTo(0, 0);
        loadCurrentPage();
    });
}
window.addEventListener("popstate", loadCurrentPage);
addEyes();
el("mqtt_url").addEventListener("input", () => {
    followBroker();
    showVerify();
});
el("mqtt_verify").addEventListener("change", showVerify);
// A field that needs attention may be in a closed part of the form.
document.addEventListener("invalid", ({target}) => {
    const details = target.closest("details");
    if (details) details.open = true;
}, true);
loadCurrentPage();
refreshStatus();
updateReading();
setInterval(() => { if (!document.hidden) refreshStatus(); }, 10e3);
setInterval(() => { if (!document.hidden) updateReading(); }, 30e3);
setInterval(updateMeters, 3e3);
