import { describe, expect, it } from "vitest";
import { countryName, searchText, serverLocation } from "./vpnCountry";

describe("VPN server locations", () => {
  it.each([
    ["🇫🇮 Helsinki 01", "FI", "Helsinki 01"], ["🇳🇱", "NL", ""],
    ["Amsterdam #3", "NL", "Amsterdam #3"], ["Швеция 02", "SE", "Швеция 02"],
    ["DE-01", "DE", "DE-01"], ["Provider [BR]", "BR", "Provider [BR]"],
    ["South Korea", "KR", "South Korea"], ["Türkiye", "TR", "Türkiye"],
  ])("identifies %s", (name, code, label) => {
    expect(serverLocation(name)).toEqual({ code, label });
  });

  it.each(["Streaming in HD", "Fast", "Gateway", "vpn.example.fr", "🇩🇪 → 🇬🇧"])("preserves an ambiguous label %s", (label) => {
    expect(serverLocation(label)).toEqual({ code: null, label });
  });

  it("localizes country names and searches through diacritics", () => {
    expect(countryName("DE", "en")).toBe("Germany");
    expect(countryName("DE", "ru-RU")).toBe("Германия");
    expect(searchText("Türkiye")).toBe("turkiye");
  });
});
