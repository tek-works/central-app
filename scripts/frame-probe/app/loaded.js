// Tells the harness if the app's own page ever loads inside a tool frame.
if (window.parent !== window) window.parent.postMessage({ appLoadedInFrame: true }, "*");
