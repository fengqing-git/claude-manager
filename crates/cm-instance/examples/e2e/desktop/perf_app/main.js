// A stand-in for a long Claude conversation, run by Claude Desktop's own Electron so it draws
// exactly as the app does (software raster, Wayland). Its phases report through the title.
const { app, BrowserWindow } = require('electron');
const path = require('node:path');

app.whenReady().then(() => {
  const window = new BrowserWindow({
    width: Number(process.env.PERF_WIDTH || 1200),
    height: Number(process.env.PERF_HEIGHT || 800),
    title: 'perf loading',
    backgroundColor: '#faf9f5',
  });
  window.loadFile(path.join(__dirname, 'page.html'));
});

app.on('window-all-closed', () => app.quit());
