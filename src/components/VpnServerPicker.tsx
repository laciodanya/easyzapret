import { useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import "country-flag-icons/3x2/flags.css";
import type { VpnDetails, VpnProfile } from "../lib/vpn";
import { countryName, searchText, serverLocation } from "../lib/vpnCountry";
import { Icon } from "./icons";
import { Empty, IconButton, Input, Modal, Spinner, cn } from "./ui";

function ServerFlag({ code, language }: { code: string | null; language: string }) {
  if (!code) return <span aria-hidden="true" className="flex w-[27px] shrink-0 items-center justify-center text-muted">
    <Icon name="globe" size={17} />
  </span>;
  const title = countryName(code, language);
  return <span role="img" aria-label={title} title={title}
    className={`flag:${code} shrink-0 rounded-[3px] ring-1 ring-black/15 [--CountryFlagIcon-height:18px]`} />;
}

export function VpnServerButton({ name, disabled, onClick }: {
  name?: string;
  disabled?: boolean;
  onClick: () => void;
}) {
  const { t, i18n } = useTranslation();
  const { code, label } = serverLocation(name ?? "");
  return (
    <button type="button" aria-haspopup="dialog" disabled={disabled} onClick={onClick}
      className="flex min-w-0 w-full items-center gap-3 rounded-panel border border-line bg-panel px-4 py-2.5 text-left transition-colors enabled:hover:border-line-strong disabled:opacity-50">
      <ServerFlag code={code} language={i18n.language} />
      <span className="min-w-0 flex-1">
        <span className="block text-xs text-muted">{t("vpn.serverLabel")}</span>
        <span className="block truncate text-sm font-medium">{label || (code ? countryName(code, i18n.language) : t("vpn.pickServer"))}</span>
      </span>
      <Icon name="chevronDown" size={16} className="shrink-0 text-muted" />
    </button>
  );
}

export function VpnServerPicker({ details, busy, onClose, onPick, actions }: {
  details: VpnDetails;
  busy: boolean;
  onClose: () => void;
  onPick: (id: string) => void;
  actions?: (profile: VpnProfile) => ReactNode;
}) {
  const { t, i18n } = useTranslation();
  const [query, setQuery] = useState("");
  const groups = useMemo(() => {
    const groupNames = new Map<string | null, string>(details.subscriptions.map((sub) => [sub.id, sub.name]));
    groupNames.set(null, t("vpn.manualServers"));
    const servers = details.profiles.map((profile) => {
      const { code, label } = serverLocation(profile.name);
      const groupId = groupNames.has(profile.subscriptionId) ? profile.subscriptionId : null;
      const country = code ? countryName(code, i18n.language) : "";
      const terms = [profile.name, profile.protocol, profile.server, groupNames.get(groupId)];
      if (code) terms.push(code, countryName(code, "en"), countryName(code, "ru"));
      return { profile, code, label: label || country, groupId, country, search: searchText(terms.join(" ")) };
    });
    return Array.from(groupNames, ([id, name]) => ({ id, name, servers: servers.filter((s) => s.groupId === id) }));
  }, [details, i18n.language, t]);
  const terms = searchText(query).trim().split(/\s+/).filter(Boolean);
  const visible = groups.map((group) => ({
    ...group, servers: group.servers.filter((s) => terms.every((word) => s.search.includes(word))),
  })).filter((group) => group.servers.length);
  const count = visible.reduce((sum, group) => sum + group.servers.length, 0);

  return (
    <Modal open title={t("vpn.pickServer")} size="lg" onClose={busy ? undefined : onClose}>
      <div className="relative mb-2">
        <Icon name="search" size={16} className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-muted" />
        <Input aria-label={t("vpn.searchServers")} placeholder={t("vpn.searchServers")} autoFocus disabled={busy}
          className="w-full pl-9 pr-10" value={query} onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing && count === 1) onPick(visible[0].servers[0].profile.id);
          }} />
        {query && <IconButton icon="x" label={t("vpn.clearSearch")} disabled={busy} onClick={() => setQuery("")}
          className="absolute right-1 top-1/2 -translate-y-1/2" />}
      </div>
      <div role="status" className="mb-3 flex items-center gap-2 text-xs text-muted">
        {busy ? <><Spinner size={13} />{t("common.loading")}</> : t("vpn.serverCount", { visible: count, total: details.profiles.length })}
      </div>
      <div className="max-h-[52vh] space-y-4 overflow-y-auto pb-1">
        {visible.map((group) => (
          <section key={group.id ?? "manual"}>
            <h3 className="mb-1.5 break-words text-xs font-medium text-muted">{group.name}</h3>
            <div className="divide-y divide-line overflow-hidden rounded-control border border-line">
              {group.servers.map(({ profile, code, label, country }) => {
                const active = profile.id === details.selectedProfile;
                return (
                  <div key={profile.id} className={cn("flex min-w-0 items-center gap-1", active && "bg-accent-soft", !!actions && "pr-1.5")}>
                    <button type="button" aria-pressed={active} disabled={busy} onClick={() => onPick(profile.id)}
                      className={cn("flex min-w-0 flex-1 items-center gap-3 px-3 py-2 text-left transition-colors focus-visible:-outline-offset-2 enabled:hover:bg-raised disabled:opacity-65",
                        active && "text-accent-text")}>
                      <ServerFlag code={code} language={i18n.language} />
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-sm font-medium" title={label}>{label}</span>
                        <span className="block truncate text-xs text-muted" title={profile.server}>
                          {country && searchText(country) !== searchText(label) && <>{country} · </>}{profile.server}
                        </span>
                      </span>
                      <span className="shrink-0 text-[11px] font-medium text-muted">{profile.protocol.toUpperCase()}</span>
                      <span className="flex w-4 shrink-0 justify-end">
                        {active && <Icon name="check" size={16} strokeWidth={2.25} />}
                      </span>
                    </button>
                    {actions?.(profile)}
                  </div>
                );
              })}
            </div>
          </section>
        ))}
        {count === 0 && <Empty>{t(terms.length ? "vpn.noServerMatches" : "vpn.noProfiles")}</Empty>}
      </div>
    </Modal>
  );
}
