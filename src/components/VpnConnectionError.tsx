import { useTranslation } from "react-i18next";
import { useStore } from "../lib/store";
import { vpnErrorText } from "../lib/vpn";
import { Button, Note } from "./ui";

export function VpnConnectionError({ error }: { error: string }) {
  const { t } = useTranslation();
  const openVpnLog = useStore((s) => s.openVpnLog);
  const code = error.match(/^vpn_[a-z_0-9]+/)?.[0];
  return <div role="alert" className="text-left">
    <Note tone="fail" title={t("vpn.connectionError")} action={
      <Button size="sm" icon="file" onClick={openVpnLog}>{t("vpn.openVpnLog")}</Button>
    }>
      <span className="selectable">{vpnErrorText(t, error)}</span>
      {code && <code className="selectable mt-1 block break-words text-xs">{code}</code>}
    </Note>
  </div>;
}
