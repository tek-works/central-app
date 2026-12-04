// Runs in the app's own page, framing the tool the way the UI does.
function (setup) {
    const frame = document.createElement("iframe");
    const seen = { messages: [] };
    const invoke = window.__TAURI_INTERNALS__.invoke;
    let report = null;

    frame.setAttribute("sandbox", "allow-scripts");

    window.addEventListener("message", async (event) => {
        const data = event.data || {};
        if (data.appLoadedInFrame) seen.appLoadedInFrame = true;
        if (event.source !== frame.contentWindow) return;

        if (data.probe === "ready") {
            frame.contentWindow.postMessage({ attack: setup.attack }, "*");
        } else if (data.probe === "results") {
            report = data.results;
        } else if (data.probe === "done") {
            // Main-page IPC still works, or this would never arrive.
            await invoke("probe_report", { report: { ...report, harness: seen, late: data.late } });
            // Last: the tool page as the top document, as a stray navigation
            // would leave it.
            setTimeout(() => (location.href = setup.url + "?top"), 4000);
        } else if (data.tw === 1) {
            const reply = { tw: 1, id: data.id };
            try {
                reply.result = await invoke("tool_call", {
                    sessionId: setup.sessionId,
                    method: data.method,
                    params: data.params ?? null,
                });
                reply.ok = true;
            } catch (error) {
                reply.ok = false;
                reply.error = error;
            }
            event.source.postMessage(reply, "*");
        }
    });

    frame.src = setup.url;
    document.body.appendChild(frame);
}
