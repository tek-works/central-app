// The logic is Rust (../crate), compiled to WebAssembly. `tw.wasm` loads the
// tool's own .wasm file; the page itself may not fetch anything.
const $ = (id) => document.getElementById(id);

async function main() {
    const { instance } = await tw.wasm.instantiate("checksum.wasm");
    const { memory, input, checksum } = instance.exports;

    function update() {
        const bytes = new TextEncoder().encode($("text").value);
        // Ask for room first: that may replace memory.buffer.
        const at = input(bytes.length);
        new Uint8Array(memory.buffer, at, bytes.length).set(bytes);
        $("result").textContent = (checksum() >>> 0).toString(16).padStart(8, "0");
    }

    $("text").addEventListener("input", update);
    update();
}

main().catch((error) => ($("status").textContent = `Could not start: ${error.message}`));
