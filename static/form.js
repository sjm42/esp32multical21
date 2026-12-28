// form.js for esp32multical21

let adminToken = "";
let liveLog = null;

document.addEventListener("DOMContentLoaded", function () {
    bindForm("esp32admin", handleUnlock);
    bindForm("esp32cfg", handleCfgSubmit);
    bindForm("esp32fw", handleFwSubmit);
    bindForm("esp32reset", handleReset);
    document.getElementById("show-log").addEventListener("click", showLog);
    initUptime();
    initMeter();
    updateSignals();
    window.setInterval(updateSignals, 10e3);
});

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
        throw new Error(payload.message || `Request failed (${response.status})`);
    }
    return payload;
}

async function updateUptime() {
    const node = document.getElementById("uptime");
    if (!node) return;

    try {
        const response = await fetch("/uptime");
        const json = await response.json();
        node.textContent = `Uptime: ${json.uptime} s`;
    } catch (_error) {
        node.textContent = "Uptime unavailable";
    }
}

function initUptime() {
    if (!document.getElementById("uptime")) return;
    updateUptime();
    window.setInterval(updateUptime, 30e3);
}

function alarmText(reading) {
    const names = {leak: "Leak", burst: "Burst", dry: "Dry", reverse_flow: "Reverse flow"};
    const active = Object.keys(names).filter((field) => reading[field]).map((field) => names[field]);
    const code = "0x" + reading.info_codes.toString(16).padStart(4, "0");
    return active.length ? `<strong class="alarm">${active.join(", ")}</strong> (${code})` : `None (${code})`;
}

async function updateMeter() {
    const node = document.getElementById("meter");
    if (!node) return;

    try {
        const response = await fetch("/meter");
        const json = await response.json();
        if (json.total_m3 !== undefined) {
            node.innerHTML = "<table>" +
                "<tr><td>Total:</td><td>" + json.total_m3.toFixed(3) + " m3 (" + json.total_l + " l)</td></tr>" +
                "<tr><td>Month start:</td><td>" + json.month_start_m3.toFixed(3) + " m3 (" + json.month_start_l + " l)</td></tr>" +
                "<tr><td>Flow temp:</td><td>" + json.flow_temp + " &deg;C</td></tr>" +
                "<tr><td>Ambient temp:</td><td>" + json.ambient_temp + " &deg;C</td></tr>" +
                "<tr><td>Meter alarms:</td><td>" + alarmText(json) + "</td></tr>" +
                "<tr><td>Timestamp:</td><td>" + json.timestamp + "</td></tr>" +
                "<tr><td>Data received at:</td><td>" + json.timestamp_s + "</td></tr>" +
                "</table>";
        } else {
            node.innerHTML = "<p>No meter reading yet</p>";
        }
    } catch (_error) {
        node.innerHTML = "<p>Error fetching meter data</p>";
    }
}

function initMeter() {
    if (!document.getElementById("meter")) return;
    updateMeter();
    window.setInterval(updateMeter, 30e3);
}

async function updateSignals() {
    const wifi = document.getElementById("wifi-signal");
    const wmbus = document.getElementById("wmbus-signal");
    let status;
    try {
        const response = await fetch("/status", {cache: "no-store"});
        if (response.ok) status = await response.json();
    } catch (_error) {
        // A dropped request may indicate that station Wi-Fi is down.
    }
    wifi.textContent = Number.isFinite(status?.wifi_rssi_dbm)
        ? `Wi-Fi signal: ${status.wifi_rssi_dbm} dBm`
        : "Wi-Fi signal unavailable";
    document.getElementById("update-state").hidden = !status?.updating;
    if (status?.setup && !status.admin_token_set && document.getElementById("settings").hidden) {
        try {
            await loadSettings(true);
        } catch (_error) {
            // Retry on the next status refresh.
        }
    }
    wmbus.textContent = status?.wmbus
        ? `wMBus signal: ${status.wmbus.rssi_dbm} dBm (${status.wmbus.age_s} s ago)`
        : "wMBus signal unavailable";
}

function authorization() {
    return adminToken ? {"Authorization": `Bearer ${adminToken}`} : {};
}

async function loadSettings(enroll = false) {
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
    token.required = enroll && response.enroll;
    token.placeholder = token.required ? "At least 16 characters" : "Leave blank to keep";
    document.getElementById("settings").hidden = false;
    document.getElementById("maintenance").hidden = response.enroll;
    if (response.enroll) {
        document.forms.esp32admin.hidden = true;
    }
}

async function handleUnlock(event) {
    event.preventDefault();
    liveLog?.abort();
    const form = event.currentTarget;
    adminToken = form.elements.token.value;
    try {
        await loadSettings();
        form.elements.token.value = "";
        setFormStatus(form, "ok", "Administration unlocked");
    } catch (error) {
        adminToken = "";
        document.getElementById("settings").hidden = true;
        document.getElementById("maintenance").hidden = true;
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
    const output = document.getElementById("log");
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
