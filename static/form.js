// form.js for esp32multical21

const TOKEN_KEY = "esp32multical21.token";
const PATHS = {
    overview: "/", meters: "/meters", settings: "/settings", maintenance: "/maintenance", log: "/live-log",
};
const ALL_TABS = Object.keys(PATHS);

// Kept until this browser tab closes, so that a reload stays unlocked.
let adminToken = sessionStorage.getItem(TOKEN_KEY) ?? "";
let settingsLoaded = false;
let openTabs = adminToken ? ALL_TABS : ["overview"];
let liveLog = null;

document.addEventListener("DOMContentLoaded", function () {
    bindForm("esp32admin", handleUnlock);
    bindForm("esp32cfg", handleCfgSubmit);
    bindForm("esp32fw", handleFwSubmit);
    bindForm("esp32reset", handleReset);
    document.getElementById("show-log").addEventListener("click", showLog);
    document.getElementById("lock").addEventListener("click", lock);
    for (const link of document.querySelectorAll("a[data-tab]")) {
        link.addEventListener("click", (event) => {
            if (event.ctrlKey || event.metaKey || event.shiftKey) return;
            event.preventDefault();
            openTab(link.dataset.tab);
        });
    }
    window.addEventListener("popstate", showTab);
    showTab();
    initMeter();
    updateStatus();
    window.setInterval(updateStatus, 10e3);
    window.setInterval(updateMeters, 3e3);
});

function openTab(id) {
    if (window.location.pathname !== PATHS[id]) window.history.pushState(null, "", PATHS[id]);
    showTab();
}

// The address names the tab, so the back button, reloads, and bookmarks work.
function showTab() {
    const wanted = ALL_TABS.find((id) => PATHS[id] === window.location.pathname) ?? "overview";
    const active = openTabs.includes(wanted) ? wanted : "overview";
    for (const id of ALL_TABS) {
        document.getElementById(`tab-${id}`).hidden = id !== active;
        const link = document.querySelector(`.tabs a[data-tab="${id}"]`);
        link.hidden = !openTabs.includes(id);
        if (id === active) link.setAttribute("aria-current", "page");
        else link.removeAttribute("aria-current");
    }
    const notice = document.getElementById("notice");
    notice.hidden = active === wanted;
    notice.textContent = "Unlock with the admin token to open that page.";
    if (active === "meters") updateMeters();
}

function setOpenTabs(tabs) {
    openTabs = tabs;
    showTab();
}

function bindForm(name, handler) {
    const form = document.querySelector(`form[name='${name}']`);
    if (!form) return;
    ensureStatusNode(form);
    form.addEventListener("submit", handler);
}

function ensureStatusNode(form) {
    let status = form.querySelector(".form-status");
    if (status) return status;

    status = document.createElement("div");
    status.className = "form-status";
    status.setAttribute("role", "status");
    status.setAttribute("aria-live", "polite");
    status.hidden = true;
    form.appendChild(status);
    return status;
}

function setFormStatus(form, kind, message) {
    const status = ensureStatusNode(form);
    status.hidden = !message;
    status.className = `form-status${kind ? ` is-${kind}` : ""}`;
    status.textContent = message || "";
}

function setFormBusy(form, busy, busyLabel) {
    const submit = form.querySelector("input[type='submit']");
    if (!submit) return;

    if (busy) {
        if (!submit.dataset.label) submit.dataset.label = submit.value;
        submit.disabled = true;
        submit.value = busyLabel || "Working...";
    } else {
        submit.disabled = false;
        if (submit.dataset.label) submit.value = submit.dataset.label;
    }
}

async function fetchPayloadOrError(url, options) {
    const response = await fetch(url, options);
    const contentType = response.headers.get("content-type") || "";

    let payload;
    if (contentType.includes("application/json")) {
        payload = await response.json();
    } else {
        const text = await response.text();
        payload = {message: (text || "").trim()};
    }

    if (!response.ok || payload.ok === false) {
        const error = new Error(payload.message || `Request failed (${response.status})`);
        error.status = response.status;
        throw error;
    }
    return payload;
}

function alarmText(reading) {
    const names = {leak: "Leak", burst: "Burst", dry: "Dry", reverse_flow: "Reverse flow"};
    const active = Object.keys(names).filter((field) => reading[field]).map((field) => names[field]);
    const code = "0x" + reading.info_codes.toString(16).padStart(4, "0");
    return active.length ? `<strong class="alarm">${active.join(", ")}</strong> (${code})` : `None (${code})`;
}

async function updateMeter() {
    const node = document.getElementById("meter");
    try {
        const response = await fetch("/meter");
        const reading = await response.json();
        if (reading.total_m3 === undefined) {
            node.replaceChildren(element("p", "", "No reading yet. Meters usually send one every minute or two."));
            return;
        }
        const received = new Date(reading.timestamp * 1000).toLocaleString();
        node.replaceChildren(
            element("p", "total", reading.total_m3.toFixed(3), element("small", "", " m³")),
            element("p", "", `Received ${received}`),
            readingFacts(reading, false));
    } catch (_error) {
        node.replaceChildren(element("p", "", "The reading is not available right now."));
    }
}

function initMeter() {
    updateMeter();
    window.setInterval(updateMeter, 30e3);
}

function setBadge(id, state, text) {
    const badge = document.getElementById(id);
    badge.dataset.state = state;
    if (badge.textContent !== text) badge.textContent = text;
}

async function updateStatus() {
    let status;
    try {
        const response = await fetch("/status", {cache: "no-store"});
        if (response.ok) status = await response.json();
    } catch (_error) {
        // A dropped request may indicate that station Wi-Fi is down.
    }
    if (!status) setBadge("mode-badge", "bad", "Offline");
    else if (status.updating) setBadge("mode-badge", "warn", "Updating");
    else if (status.setup) setBadge("mode-badge", "warn", "Setup mode");
    else setBadge("mode-badge", "on", "Online");

    const show = (id, text) => { document.getElementById(id).textContent = text; };
    show("wifi-signal", Number.isFinite(status?.wifi_rssi_dbm) ? `${status.wifi_rssi_dbm} dBm` : "–");
    show("wmbus-signal", status?.wmbus
        ? `${status.wmbus.rssi_dbm.toFixed(1)} dBm, ${formatAge(status.wmbus.age_s)}`
        : "not heard yet");
    show("uptime", status ? formatDuration(status.uptime_s) : "–");
    show("heap", status ? `${Math.round(status.heap_free / 1024)} KiB` : "–");

    if (status?.setup && !status.admin_token_set && !openTabs.includes("settings")) {
        try {
            await loadSettings();
            document.forms.esp32admin.hidden = true;
            setOpenTabs(["overview", "settings"]);
            openTab("settings");
        } catch (_error) {
            // Retry on the next status refresh.
        }
    } else if (adminToken && !settingsLoaded && status && !status.updating) {
        // After a reload, or when the device was busy.
        try {
            await unlock();
        } catch (error) {
            setFormStatus(document.forms.esp32admin, "error", error.message);
        }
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

function fact(label, value) {
    return element("div", "", element("dt", "", label), element("dd", "", value));
}

function readingFacts(reading, withTotal = true) {
    const alarms = document.createElement("span");
    alarms.innerHTML = alarmText(reading);
    return element("dl", "facts",
        ...(withTotal ? [fact("Total", `${reading.total_m3.toFixed(3)} m³`)] : []),
        fact("This month", `${reading.total_l - reading.month_start_l} l`),
        fact("At month start", `${reading.month_start_m3.toFixed(3)} m³`),
        fact("Water", `${reading.flow_temp} °C`),
        fact("Surroundings", `${reading.ambient_temp} °C`),
        fact("Alarms", alarms));
}

function createCard(id, own) {
    const card = element("article", own ? "meter-card own" : "meter-card");
    card.dataset.id = id;
    const heading = element("h3", "", id);
    if (own) {
        card.append(element("header", "", heading, element("span", "badge", "Your meter")));
    } else {
        const use = element("button", "small", "Use this");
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
    const signal = element("meter", "signal");
    Object.assign(signal, {min: -110, max: -50, low: -95, high: -80, optimum: -50, value: meter.rssi_dbm});
    signal.setAttribute("aria-hidden", "true");
    body.replaceChildren(
        element("p", "", `${model}, ${meter.medium}`),
        element("div", "signal-row", signal, element("strong", "", `${meter.rssi_dbm.toFixed(1)} dBm`)),
        element("p", "", `Last heard ${card.dataset.heardAt}`),
        element("p", "", `${formatAge(meter.age_s)}, ${meter.packets} packet${meter.packets === 1 ? "" : "s"}`));
    if (reading) body.append(readingFacts(reading));

    if (isNew && wasHeard) {
        card.classList.remove("received");
        void card.offsetWidth; // Restart the animation.
        card.classList.add("received");
    }
}

async function updateMeters() {
    if (document.getElementById("tab-meters").hidden || document.hidden) return;
    const note = document.getElementById("meters-note");
    const list = document.getElementById("meter-cards");
    try {
        const {setup, own_id, reading, meters} = await fetchPayloadOrError("/nearby", {
            headers: authorization(), cache: "no-store",
        });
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

function selectMeter(id) {
    openTab("settings");
    const form = document.forms.esp32cfg;
    form.elements.namedItem("meter_id").value = id;
    const key = form.elements.namedItem("meter_key");
    key.scrollIntoView({block: "center", behavior: "smooth"});
    key.focus({preventScroll: true});
    setFormStatus(form, "busy", `Meter ${id} chosen but not saved yet. Enter its key and submit.`);
}

function authorization() {
    return adminToken ? {"Authorization": `Bearer ${adminToken}`} : {};
}

// Until the device's settings are in the form, submitting it would replace them with defaults.
function setSettingsLoaded(loaded) {
    settingsLoaded = loaded;
    document.querySelector("form[name='esp32cfg'] input[type='submit']").disabled = !loaded;
}

async function loadSettings() {
    const response = await fetchPayloadOrError("/conf", {headers: authorization(), cache: "no-store"});
    const form = document.forms.esp32cfg;
    for (const [name, value] of Object.entries(response.config)) {
        const field = form.elements.namedItem(name);
        if (!field) continue;
        if (field.type === "checkbox") field.checked = value;
        else field.value = value;
    }
    for (const [name, set] of Object.entries({
        wifi_pass: response.wifi_password_set,
        meter_key: response.meter_key_set,
        mqtt_url: response.mqtt_url_set,
    })) {
        const field = form.elements.namedItem(name);
        field.value = "";
        field.placeholder = set ? "Saved. Leave blank to keep." : "";
    }
    const token = form.elements.namedItem("admin_token");
    token.value = "";
    token.required = response.enroll;
    token.placeholder = token.required ? "At least 16 characters" : "Leave blank to keep";
    setSettingsLoaded(true);
}

async function unlock() {
    try {
        await loadSettings();
    } catch (error) {
        // Keep the token when the device is only busy or unreachable.
        if (error.status === 401) lock();
        throw error;
    }
    sessionStorage.setItem(TOKEN_KEY, adminToken);
    const form = document.forms.esp32admin;
    form.elements.token.value = "";
    form.hidden = true;
    setFormStatus(form, "", "");
    document.getElementById("lock").hidden = false;
    setBadge("access-badge", "on", "Admin");
    setOpenTabs(ALL_TABS);
}

function lock() {
    liveLog?.abort();
    adminToken = "";
    sessionStorage.removeItem(TOKEN_KEY);
    document.forms.esp32cfg.reset();
    setSettingsLoaded(false);
    document.getElementById("meter-cards").replaceChildren();
    document.getElementById("log-lines").textContent = "";
    document.forms.esp32admin.hidden = false;
    document.getElementById("lock").hidden = true;
    setBadge("access-badge", "off", "Locked");
    setOpenTabs(["overview"]);
}

async function handleUnlock(event) {
    event.preventDefault();
    const form = event.currentTarget;
    adminToken = form.elements.token.value.trim();
    try {
        await unlock();
    } catch (error) {
        setFormStatus(form, "error", error.message);
    }
}

async function submit(form, pending, action) {
    setFormBusy(form, true, pending);
    setFormStatus(form, "busy", pending);
    try {
        const response = await action();
        setFormStatus(form, "ok", response.message);
    } catch (error) {
        setFormStatus(form, "error", error.message);
    } finally {
        setFormBusy(form, false);
    }
}

async function handleCfgSubmit(event) {
    event.preventDefault();
    const form = event.currentTarget;
    const settings = Object.fromEntries(new FormData(form));
    for (const field of form.querySelectorAll('input[type="checkbox"]')) {
        settings[field.name] = field.checked;
    }
    settings.v4mask = Number(settings.v4mask);
    await submit(form, "Saving settings…", () => fetchPayloadOrError(form.action, {
        method: "POST",
        headers: {...authorization(), "Content-Type": "application/json"},
        body: JSON.stringify(settings),
    }));
}

async function handleFwSubmit(event) {
    event.preventDefault();
    const form = event.currentTarget;
    const image = form.elements.image.files[0];
    const url = form.elements.url.value.trim();
    const ca_pem = form.elements.ca_pem.value.trim();
    const insecure = form.elements.insecure.checked;
    if (!image && !/^https?:\/\//.test(url)) {
        setFormStatus(form, "error", "Choose a firmware file or enter an HTTP(S) URL");
        return;
    }
    const warning = !image && insecure
        ? "WARNING: TLS certificate verification is off. The device cannot tell who is sending the firmware.\n\n"
        : "";
    if (!window.confirm(`${warning}Update the firmware and reboot the device?`)) return;

    await submit(form, "Updating firmware…", () => fetchPayloadOrError(image ? "/fw/upload" : form.action, {
        method: "POST",
        headers: authorization(),
        body: image || new URLSearchParams({url, ca_pem, insecure}),
    }));
}

async function handleReset(event) {
    event.preventDefault();
    if (!window.confirm("Erase the device settings and reboot?")) return;
    const form = event.currentTarget;
    await submit(form, "Resetting settings…", () => fetchPayloadOrError(form.action, {
        method: "POST",
        headers: authorization(),
    }));
}

async function showLog() {
    if (liveLog) {
        liveLog.abort();
        return;
    }
    const controller = new AbortController();
    liveLog = controller;
    const button = document.getElementById("show-log");
    const status = document.getElementById("log-status");
    const output = document.getElementById("log-lines");
    button.textContent = "Stop live log";
    status.hidden = false;
    status.textContent = "Connecting…";
    output.hidden = false;
    output.textContent = "";
    try {
        const response = await fetch("/log/live", {
            headers: authorization(), cache: "no-store", signal: controller.signal,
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
