// The page about Livecarrier: English at "/", Japanese under "/ja/". Files only, nothing runs on the server.
import { defineConfig } from "astro/config";

export default defineConfig({
  site: "https://livecarrier.seventh-well.com",
  trailingSlash: "always",
  build: { format: "directory" },
});
