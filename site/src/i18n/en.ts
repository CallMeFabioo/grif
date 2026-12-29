import type { Copy } from "./types";

export const en: Copy = {
  locale: "en",
  path: "/en/",
  other: { locale: "pt-BR", path: "/", label: "Português" },
  title: "Grif: record part of your screen as a GIF",
  description:
    "Grif records an area of your screen and saves it as a GIF on your computer. Free and open source, for Windows 11 and Macs with Apple silicon.",
  shareImage: "/share-en.png",
  shareAlt: "Grif, with an area of the screen selected for recording",
  skip: "Skip to content",
  menuLabel: "Main",
  menu: { features: "Features", shortcuts: "Shortcuts", privacy: "Privacy" },
  download: "Download",
  hero: {
    title: "From screen",
    end: "to chat.",
    text: "Record part of your screen as a GIF. Trim the clip and drag it into a conversation.",
    download: "Download for",
    other: "Get it for",
    demo: "A seaside tram. Move the selection with the arrow keys or resize with Shift and the arrow keys.",
  },
  sample: {
    title: "Get the timing right.",
    text: "Trim the start, change the speed or hold the final frame. Grif saves a copy and keeps the original recording.",
    free: "Free and open source.",
    filename: "tram-ride.gif",
    caption: "Is this the part?",
  },
  extras: {
    title: "Record the same way every time?",
    items: [
      {
        name: "Favorite areas",
        text: "Save up to four areas with their masks. Confirm the selection next time you record.",
      },
      {
        name: "Recording profiles",
        text: "Save the frame rate, time limit and cursor settings together. Apply a different profile before recording.",
      },
      {
        name: "Automatic copying",
        text: "After saving, open the preview, copy the file to paste into chat, or do both.",
      },
      { name: "File management", text: "Rename a recording or move it to the Trash from Grif." },
      {
        name: "Command line",
        text: "Specify a duration and an area in physical pixels on a single monitor to record without opening the interface.",
      },
    ],
  },
  groups: {
    record: {
      title: "Choose the area.",
      lead: "The rest of the screen stays out, and so do the controls.",
    },
    show: { title: "Show every step.", lead: "People can see where you clicked." },
    edit: {
      title: "Get the timing right.",
      lead: "Edits save a new file and keep the original.",
    },
    send: { title: "Send it.", lead: "The preview opens as soon as you stop." },
  },
  features: {
    area: { name: "An area", text: "Drag around what you want to show, on any monitor." },
    window: { name: "A window", text: "Point at it to highlight it and click to choose it." },
    pause: { name: "Pause halfway", text: "The clock stops, then continues in the same GIF." },
    replay: {
      name: "What just happened",
      text: "With replay on, save the last 10, 20 or 30 seconds.",
    },
    mask: { name: "Cover something private", text: "Draw an opaque mask before you record." },
    halo: { name: "Cursor halo", text: "A circle follows the pointer." },
    clicks: { name: "Click rings", text: "Every click shows in the recording." },
    keys: {
      name: "Shortcuts on screen",
      text: "Shows Ctrl+C, Ctrl+V and Ctrl+Z when you use them.",
    },
    zoom: { name: "Zoom", text: "Moves in on the place you click." },
    trim: { name: "Trim the ends", text: "Drag the handles or type the exact time." },
    speed: { name: "Change the speed", text: "From half to double." },
    idle: { name: "Shorten the wait", text: "Cut down the stretches where nothing changes." },
    freeze: { name: "Hold the end", text: "The last frame stays for as long as you want." },
    copy: {
      name: "Copy or drag",
      text: "Paste the file into a chat, or drag the preview there.",
    },
    limit: {
      name: "Fit the limit",
      text: "Grif tries to reach 2, 5 or 10 MB, or the size you ask for.",
    },
    recent: { name: "Find it again", text: "Your last five GIFs are in the tray menu." },
  },
  shortcuts: {
    title: "One shortcut starts and stops.",
    lead: "You can change it.",
    rows: [
      { keys: ["Ctrl", "Alt", "G"], action: "Select, start and save" },
      { keys: ["E"], action: "Adjust the area before recording" },
      { keys: ["Shift"], drag: "and drag", action: "Keep the 16:9 ratio" },
      { keys: ["Tab"], action: "Send the area to the next monitor while adjusting" },
      { keys: ["Esc"], action: "Cancel and discard" },
    ],
    mac: "On a Mac, the shortcut is Control+Option+G.",
  },
  privacy: {
    title: "Your recordings stay with you.",
    text: "Grif records without the internet and collects no usage data. Its only connection is to GitHub, to look for new versions, and you can turn that off.",
    source: "The code is open, under the MIT license.",
  },
  systems: {
    title: "Download Grif",
    windows: {
      text: "Tested on 64-bit Windows 11. It doesn’t need an administrator. SmartScreen may warn you, because the installer doesn’t have a signature that Windows recognizes yet.",
      download: "Download .exe",
    },
    macos: {
      text: "A first version, for Macs with Apple silicon and macOS 15. It hasn’t been tested on Retina displays yet. The first time, allow it in Privacy & Security.",
      download: "Download .dmg",
    },
  },
  madeBy: "Made by",
  notFound: {
    title: "Page not found",
    text: "The address changed or never existed.",
    back: "Go to the start",
  },
  client: {
    playSample: "Play example",
    pauseSample: "Pause example",
    record: "Record",
    pause: "Pause",
    resume: "Resume",
    stop: "Stop",
    reset: "Reset",
    save: "Save GIF",
    again: "Again",
    busy: "Encoding…",
    error: "Could not load the scene or create the GIF. Please try again.",
    speed: "Speed",
    animate: "Play scene",
    freeze: "Pause scene",
    hints: {
      ready: "Drag the frame or draw a new one. Record up to 10 seconds of the scene.",
      selecting: "Release to confirm the area.",
      recording: "Recording only the tram scene. Recording stops after 10 seconds.",
      paused: "Recording paused. Resume the same GIF or stop to watch it.",
      saved: "Review the clip and choose a speed before downloading.",
    },
    figure: "Demo: {name}",
  },
};
