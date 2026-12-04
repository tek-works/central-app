// Runs inside Site check's page, after it. Registers only through the extension
// point the tool declares.
tw.extensions.add("result-details", {
    label: "Addresses",
    async describe({ url }) {
        const host = new URL(url).hostname.replace(/^\[|\]$/g, "");
        const { addresses, error } = await tw.net.resolve({ host });
        return error ?? addresses.join(", ");
    },
});
