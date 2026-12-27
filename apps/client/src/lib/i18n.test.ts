import { it, expect } from "vitest";
import { translate } from "./i18n";
import { phases, bytes } from "./share";
it("translates transfer phases without altering Portuguese", () => {
  for (const text of Object.values(phases)) {
    expect(translate("en", text)).not.toBe(text);
    expect(translate("pt-BR", text)).toBe(text);
  }
});
it("formats large sizes without truncating to 32 bits", () => {
  expect(bytes(100_000_000_000, "pt-BR")).toBe("93,1 GiB");
  expect(bytes(100_000_000_000, "en")).toBe("93.1 GiB");
});
it("preserves unknown messages and translates compression progress", () => {
  expect(translate("en", "constructor")).toBe("constructor");
  expect(translate("en", "Compactando pasta · 42%")).toBe(
    "Compressing folder · 42%",
  );
});
