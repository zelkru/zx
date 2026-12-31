import sitemap from "@astrojs/sitemap";
import { defineConfig } from "astro/config";

const locales = { en: "en", es: "es" };

export default defineConfig({
  site: "https://zx.euxora.net",
  trailingSlash: "never",
  build: { format: "file", inlineStylesheets: "always" },
  i18n: { defaultLocale: "en", locales: Object.keys(locales) },
  integrations: [sitemap({ i18n: { defaultLocale: "en", locales } })],
});
