import { Canvas, Scroll, Text, View } from "nsh";
import { Button, Divider } from "./Controls";
import { ConnectionActions } from "./Navigation";
import { Icon } from "./Icon";
import { card, colors as c, fill, heading, label, row } from "./theme";
import { chooseConnection, monitorError, name, sample, selected, stats, trend, visit } from "./workspace";

function Gauge(p: { title: string; value?: number; hint?: string; graph?: boolean }) {
  return (
    <View style={{ ...card(), padding: 15, gap: 9 }}>
      <Text style={{ ...label(), fontWeight: "600" }}>{p.title}</Text>
      <View style={{ ...row, gap: 9, flexWrap: "wrap" }}>
        <Text style={{ fontSize: 19, fontWeight: "600", color: c().accent }}>
          {p.value === undefined ? "—" : Math.round(p.value) + "%"}
        </Text>
        <Text style={{ color: c().muted, fontSize: 11 }}>{p.hint || ""}</Text>
      </View>
      <View style={{ height: 5, borderRadius: 3, backgroundColor: c().track, overflow: "hidden" }}>
        <View
          style={{
            height: 5,
            width: Math.max(0, Math.min(100, p.value || 0)) + "%",
            backgroundColor: (p.value || 0) > 90 ? c().danger : c().accent,
          }}
        />
      </View>
      {p.graph
        ? (
          <Canvas
            style={{ height: 64 }}
            draw={(ctx, size) => {
              const samples = trend();
              ctx.strokeStyle = c().subtle;
              ctx.lineWidth = 1;
              for (let i = 1; i < 4; i++) {
                ctx.beginPath();
                ctx.moveTo(0, size.height * i / 4);
                ctx.lineTo(size.width, size.height * i / 4);
                ctx.stroke();
              }
              if (!samples.length) return;
              ctx.beginPath();
              samples.forEach((value, i) => {
                const x = size.width * i / Math.max(1, samples.length - 1);
                const y = size.height * (1 - Math.min(100, Math.max(0, value)) / 100) - 1;
                if (i) ctx.lineTo(x, y);
                else ctx.moveTo(x, y);
              });
              ctx.lineWidth = 2;
              ctx.strokeStyle = c().accent;
              ctx.stroke();
            }}
          />
        )
        : null}
    </View>
  );
}

export function Monitor(p: { compact?: boolean }) {
  return (
    <Scroll
      smoothWheel
      testID={p.compact ? "monitor-compact" : "monitor-page"}
      style={{ ...fill, backgroundColor: p.compact ? c().side : c().canvas }}
      contentStyle={{ padding: p.compact ? 15 : 24, gap: 14 }}
    >
      <View style={{ ...row, gap: 9, flexWrap: "wrap" }}>
        <Icon name="monitor" size={17} color={c().accent} />
        <Text style={{ ...heading(), flex: 1, fontSize: p.compact ? 14 : 19 }}>
          {p.compact ? "资源监控" : name(selected()) + " · 监控"}
        </Text>
        {p.compact
          ? <Button text="详情" icon="right" compact click={() => visit("监控")} />
          : (
            <View style={{ ...row, gap: 5 }}>
              <Button id="choose-monitor" text="选择连接" compact icon="server" click={chooseConnection} />
              <ConnectionActions />
              {selected()
                ? <Button text="本机" compact icon="laptop" click={() => visit("监控", "")} />
                : null}
              <Button text="刷新" compact icon="reboot" click={()=>sample(true)} />
            </View>
          )}
      </View>
      {monitorError() ? <Text style={{ fontSize: 12, color: c().danger }}>{monitorError()}</Text> : null}
      <Text style={label()}>{stats() ? stats()!.os + "  ·  " + stats()!.uptime : "等待采样…"}</Text>
      <Gauge
        title="CPU 使用率"
        graph={stats()?.cpu != null}
        value={stats()?.cpu ?? undefined}
        hint={stats() ? stats()!.cores + " 核" : ""}
      />
      <Gauge title="内存使用率" value={stats()?.memory} hint={stats()?.ram} />
      <Gauge title="磁盘使用率" value={stats()?.disk} hint={stats()?.space} />
      <View style={{ ...card(), padding: 16, gap: 12 }}>
        <Text style={label()}>网络吞吐</Text>
        <View style={{ ...row, flexWrap: "wrap", gap: 16 }}>
          <Text style={{ fontSize: 13, color: c().accent }}>{"↓  " + (stats()?.rx || "—")}</Text>
          <Text style={{ fontSize: 13, color: c().lavender }}>{"↑  " + (stats()?.tx || "—")}</Text>
        </View>
      </View>
      {!p.compact && stats()?.volumes?.length
        ? (
          <View style={{ ...card(), gap: 12, padding: 16 }}>
            <Text style={label()}>磁盘分区</Text>
            <Divider />
            {stats()!.volumes.map((v) => (
              <View style={row}>
                <Text selectable style={{ ...label(), flex: 1 }}>{v.name}</Text>
                <Text style={label()}>{Math.round(v.used) + "%"}</Text>
              </View>
            ))}
          </View>
        )
        : null}
    </Scroll>
  );
}
