// The page about Livecarrier: English at "/", Japanese under "/ja/". Files only, nothing runs on the server.
import { defineConfig } from "astro/config";

export default defineConfig({
  site: "https://livecarrier.seventh-well.com",
  trailingSlash: "always",
  build: { format: "directory" },
  // Keep every font a file of its own: the page's rules (public/_headers) load fonts from this site only, not from data: URLs.
  vite: { build: { assetsInlineLimit: 0 } },
});
