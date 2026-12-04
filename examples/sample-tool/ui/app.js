// A sample of the host functions. `tw` is provided by TekWorks.
const $ = (id) => document.getElementById(id);
const say = (text) => ($("status").textContent = text);

// Add-ons contribute { label, describe(result) => Promise<string> }.
const extras = [];
tw.extensions.on("result-details", (extra) => extras.push(extra));

// The address is typed by the user: never build HTML from it.
function element(tag, text) {
    const node = document.createElement(tag);
    node.textContent = text;
    return node;
}

async function check(url) {
    say("Checking...");
    $("details").replaceChildren();
    const result = await tw.net.http({ url, method: "HEAD" });
    say(result.status ? `Status ${result.status} in ${result.latencyMs} ms` : `No answer: ${result.error}`);
    await tw.storage.put({
        dataType: "checks",
        series: url.slice(0, 120),
        data: { url, status: result.status, ms: result.latencyMs },
    });
    for (const extra of extras) {
        const line = element("li", `${extra.label}: `);
        $("details").append(line);
        try {
            line.append(await extra.describe({ url, ...result }));
        } catch (error) {
            line.append(error.message);
        }
    }
    await history();
}

async function history() {
    const { items } = await tw.storage.query({ dataType: "checks", limit: 20 });
    $("history").replaceChildren(
        ...items.map((record) => {
            const row = document.createElement("tr");
            row.append(
                element("td", new Date(record.time).toLocaleString()),
                element("td", record.data.url),
                element("td", record.data.status || "-"),
                element("td", record.data.ms),
            );
            return row;
        }),
    );
}

async function monitors() {
    const list = await tw.monitors.list();
    $("monitors").replaceChildren(
        ...list.map((monitor) => {
            const state = monitor.down === null ? "not checked yet" : monitor.down ? "down" : "up";
            const item = element("li", `${monitor.target} (${state}) `);
            const remove = element("button", "Stop");
            remove.addEventListener("click", () => run(async () => (await tw.monitors.remove(monitor.id), monitors())));
            item.append(remove);
            return item;
        }),
    );
}

async function run(work) {
    try {
        await work();
    } catch (error) {
        say(error.message);
    }
}

// The frame allows scripts only, so forms are never submitted.
$("check").addEventListener("click", () => run(() => check($("url").value.trim())));
$("form").addEventListener("keydown", (event) => {
    if (event.key === "Enter") run(() => check($("url").value.trim()));
});

$("watch").addEventListener("click", () =>
    run(async () => {
        const target = $("url").value.trim();
        const id = "m" + [...target].reduce((hash, c) => (hash * 31 + c.charCodeAt(0)) >>> 0, 7).toString(36);
        await tw.monitors.set({
            id,
            name: new URL(target).host.slice(0, 60),
            kind: "http",
            target,
            intervalSec: 300,
            failuresBeforeAlert: 2,
            enabled: true,
        });
        await monitors();
        say("Watching while TekWorks is running.");
    }),
);

$("export").addEventListener("click", () =>
    run(async () => {
        const { items } = await tw.storage.query({ dataType: "checks", limit: 500 });
        // Quoted, and a leading = + - @ defused for spreadsheets.
        const cell = (value) => `"${String(value).replace(/^[=+\-@]/, "'$&").replaceAll('"', '""')}"`;
        const text = ["time,address,status,ms", ...items.map((r) => [r.time, r.data.url, r.data.status, r.data.ms].map(cell).join(","))].join("\n");
        const { saved } = await tw.files.save({ name: "site-checks.csv", text });
        say(saved ? "Saved." : "Not saved.");
    }),
);

$("sync").addEventListener("click", () => run(() => tw.sync.request()));

tw.on("monitor-result", () => run(monitors));

run(async () => {
    await history();
    await monitors();
});
