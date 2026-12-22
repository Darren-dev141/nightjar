/** Stand-ins for Steam, Decky and the backend, for `preview.mjs`. Every PC and game is made up. */

(() => {
  const h = React.createElement;
  window.SP_REACT = React;
  window.SP_REACTDOM = ReactDOM;
  window.SP_JSX = {
    Fragment: React.Fragment,
    jsx: (type, props, key) => h(type, { ...props, key }),
    jsxs: (type, { children, ...props }, key) => h(type, { ...props, key }, ...children),
  };

  const Field = ({ label, description, children, inline }) =>
    h("div", { className: `field${inline ? " inline" : ""}` },
      h("div", null,
        label && h("div", { className: "label" }, label),
        description && h("div", { className: "description" }, description)),
      children);
  window.DFL = {
    PanelSection: ({ title, children }) => h("div", { className: "section" }, title && h("h2", null, title), children),
    PanelSectionRow: ({ children }) => h("div", { className: "row" }, children),
    Field,
    ButtonItem: ({ children, onClick, disabled, ...field }) =>
      h(Field, field, h("button", { onClick, disabled }, children)),
    DropdownItem: ({ label, rgOptions, selectedOption }) =>
      h(Field, { label, inline: true },
        h("div", { className: "choice" }, rgOptions.find((o) => o.data === selectedOption)?.label ?? "?")),
    ToggleField: ({ label, description, checked }) =>
      h(Field, { label, description, inline: true }, h("div", { className: `toggle${checked ? " on" : ""}` })),
    Focusable: ({ children, style, onClick }) => h("div", { style, onClick }, children),
    Navigation: { CloseSideMenus() {} },
    useQuickAccessVisible: () => true,
  };

  const scene = location.hash.slice(1);
  const hosts = [
    { id: "u1", name: "Living room PC", state: "playing", can_wake: true, running: { id: 1, uuid: "g1", name: "Amber Harbor" } },
    { id: "u2", name: "Workshop", state: "on", can_wake: true, running: null },
    { id: "u3", name: "Attic", state: "away", can_wake: true, running: null },
  ];
  const names = ["Amber Harbor", "Lantern Tide", "Paper Moons", "Signal Nine", "Copperfield Run", "The Quiet Ascent",
    "Hollow Orchard", "Glass Rally", "Night Ferry", "Tinker's Vale", "Vanta Drift", "Umber Keep", "Wild Meridian", "Zephyr Post"];
  const games = names.map((name, i) => ({
    id: i + 1, uuid: `g${i + 1}`, name, running: i === 0, favourite: i === 1, hidden: false,
    last_played: 1000 - i, cover: name === "Glass Rally" ? null : name, steam_app_id: i === 2 ? 42 : null,
  }));
  const drawing = (name) => {
    const hue = (names.indexOf(name) * 53) % 360;
    const words = name.split(" ").map((word, i) =>
      `<text x="150" y="${330 + i * 44}" font-size="38" font-weight="700" text-anchor="middle" fill="#fff">${word}</text>`);
    return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 450" width="300" height="450"
      font-family="sans-serif"><defs><linearGradient id="g" x2="1" y2="1"><stop stop-color="hsl(${hue} 60% 48%)"/><stop offset="1"
      stop-color="hsl(${hue + 50} 65% 18%)"/></linearGradient></defs><rect width="300" height="450" fill="url(#g)"/>
      <circle cx="${90 + (hue % 120)}" cy="150" r="80" fill="#fff" opacity=".14"/>${words.join("")}</svg>`)}`;
  };
  const answers = {
    get_nightjar: () => ({ copy: scene === "install" ? null : { kind: "flatpak", version: "8.0.2" } }),
    get_hosts: () => ({ hosts: scene === "home" ? hosts : hosts.map((pc) => ({ ...pc, state: pc.id === "u1" ? "on" : pc.state, running: null })) }),
    get_settings: () => ({ settings: { width: 0, height: 0, native_scale: 100, fps: 90, bitrate_kbps: 0, hdr: true } }),
    get_games: () => ({ host: "u1", live: true, games }),
    get_cover: (name) => ({ url: drawing(name) }),
  };
  const stream = {
    host: "u1", host_name: "Living room PC", game: "g1", game_id: 1, game_name: "Amber Harbor", width: 1280, height: 800, fps: 90,
    hdr: true, codec: "HEVC", bitrate_kbps: 30000, seconds: 640,
    live: { shown_fps: 89.6, received_fps: 90, mbps: 27.4, network_ms: 3.1, host_ms: 4.2, decode_ms: 2.2, loss_percent: 0 },
  };
  window.appStore = { GetAppOverviewByAppID: (appid) => ({ appid, display_name: "Paper Moons", BIsShortcut: () => true }) };
  window.__DECKY_SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED_deckyLoaderAPIInit = {
    connect: (version) => ({
      _version: version,
      callable: (name) => async (...args) => ({ ok: true, ...answers[name]?.(...args) }),
      addEventListener: (_, heard) => scene === "home" && setTimeout(() => heard({ ok: true, open: true, starting: false, stream }), 50),
      removeEventListener() {},
      toaster: { toast() {} },
    }),
  };

  window.showPlugin = (plugin) => {
    const scenes = { home: "While streaming", idle: "PCs and settings", games: "A PC's games", install: "Before the first installation" };
    const root = document.body.appendChild(document.createElement("div"));
    if (scene) {
      root.className = "scene";
      ReactDOM.createRoot(root).render(plugin().content);
      const openGames = setInterval(() => {
        const button = scene === "games" && [...root.querySelectorAll("button")].find((b) => b.textContent === "Games");
        if (button) {
          clearInterval(openGames);
          button.click();
        }
      }, 20);
      new ResizeObserver(() => parent.postMessage([scene, root.scrollHeight], "*")).observe(root);
      return;
    }
    root.className = "scenes";
    for (const [name, caption] of Object.entries(scenes)) {
      const figure = root.appendChild(document.createElement("figure"));
      figure.appendChild(document.createElement("figcaption")).textContent = caption;
      const frame = figure.appendChild(document.createElement("iframe"));
      frame.name = name;
      frame.src = `${location.href.split("#")[0]}#${name}`;
    }
    addEventListener("message", ({ data: [name, height] }) => {
      document.getElementsByName(name)[0].style.height = `${height}px`;
    });
  };
})();
