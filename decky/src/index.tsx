/** Decky Loader plugin entrypoint for Nightjar on SteamOS handhelds. */

import { definePlugin } from "@decky/api";
import { FaTv } from "react-icons/fa";
import { NightjarPanel, PluginErrorBoundary } from "./panel";

export default definePlugin(() => ({
  name: "Nightjar",
  titleView: <div>Nightjar</div>,
  content: (
    <PluginErrorBoundary>
      <NightjarPanel />
    </PluginErrorBoundary>
  ),
  icon: <FaTv />,
}));
