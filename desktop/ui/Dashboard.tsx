import { Topology } from "./Topology";
import { ConnectionMenu, GroupMenu, openGroup } from "./ConnectionMenu";
import { Collapsible } from "nsh/base";
import { computed, effect, List, Scroll, type ScrollRef, signal, Text, View } from "nsh";
import { Badge, Button, Divider, Dot, Empty } from "./Controls";
import { Icon } from "./Icon";
import { center, colors as c, fill, heading, label, row } from "./theme";
import {
  action,
  address,
  chooseConnection,
  connecting,
  foldedCards,
  groupTitle,
  toggleGroup,
  topologyOpen,
  primary, openGit, fileOnly, serviceType,
  disconnect,
  edit,
  groups,
  type Machine,
  machines,
  platform,
  query,
  refresh,
  select,
  selected,
  visit,
} from "./workspace";
import { Chevron, ConnectionSearch, ThemeButton } from "./Navigation";

function ConnectionCard(p: { item: Machine; width: number }) {
  const item = () => p.item;
  const id = item().connection_id;
  const device = () => platform(item());
  const isAdb = () => device() === "ADB";
  const chosen = () => id === selected();
  let last = 0;
  function choose() {
    const now = Date.now();
    if (chosen() && last && now - last < 350) {
      last = 0;
      primary(id);
    } else {
      select(id);
      last = now;
    }
  }
  const trigger = (
    <View
      testID={"card-" + id}
      style={{
        width: p.width,
        padding: 15,
        gap: 9,
        borderRadius: 14,
        borderWidth: 1,
        backgroundColor: c().tile,
        borderColor: chosen() ? c().accent : c().subtle,
      }}
      hoverStyle={{ borderColor: chosen() ? c().accent : c().line }}
    >
      <View testID={"select-card-" + id} role="button" onPress={choose} style={{ gap: 9, cursor: "pointer" }}>
        <View style={{ ...row, gap: 10 }}>
          <Dot online={item().connected} />
          <Text numberOfLines={1} style={{ ...fill, fontSize: 15, fontWeight: "600", color: c().fg }}>
            {item().name}
          </Text>
          <Badge text={device()} tone={isAdb() ? "good" : "accent"} />
        </View>
        <Text selectable numberOfLines={1} style={{ fontSize: 12, color: c().text }}>
          {address(item())}
        </Text>
        <View style={{ ...row, gap: 6 }}>
          <Icon
            name={isAdb() ? "phone" : item().auth_method === "publickey" ? "key" : "lock"}
            size={13}
            color={c().muted}
          />
          <Text style={{ fontSize: 11, color: c().muted, flex: 1 }}>
            {isAdb() ? "安卓调试桥" : item().auth_method === "publickey" ? "公钥认证" : item().auth_method === "agent" ? "SSH Agent" : "密码认证"}
          </Text>
          <Text style={{ fontSize: 11, color: item().connected ? c().good : c().muted }}>
            {item().connected ? "在线" : "未连接"}
          </Text>
        </View>
      </View>
      <Divider />
      <View style={{ ...row, gap: 3, marginHorizontal: -4 }}>
        <Button compact text={connecting() === id ? "连接中…" : serviceType(item())==="Git"?"Git":fileOnly(id)||serviceType(item())==="SFTP"?"打开":item().connected?"终端":"连接"}
          icon={serviceType(item())==="Git"?"branch":fileOnly(id)||serviceType(item())==="SFTP"?"folder":"terminal"} kind="accent" id={"terminal-" + id} click={() => primary(id)} />
        {!fileOnly(id)?<>
          {serviceType(item())!=="SFTP"?<Button compact text={isAdb()?"文件":"SFTP"} icon="folder" id={"files-" + id} click={() => visit("文件", id)} />:null}
          {!isAdb() && serviceType(item())!=="Git"?<Button compact text="Git" icon="branch" id={"git-"+id} click={()=>openGit(id)}/>:null}
          <Button compact text="监控" icon="monitor" iconOnly={item().connected&&p.width<355} click={() => visit("监控", id)} />
        </>:<Text style={label()}>文件传输</Text>}
        <View style={fill} />
        <Button compact iconOnly text="编辑" icon="edit" click={() => edit(item())} />
        {item().connected
          ? (
            <Button
              compact
              iconOnly
              text="断开"
              icon="power"
              kind="danger"
              click={() => disconnect(id)}
            />
          )
          : null}
      </View>
    </View>
  );
  return <ConnectionMenu item={item()} trigger={trigger} />;
}

// The outer scroll view owns the wheel and the scrollbar. Each group
// recycles only its visible card rows, including a partially filled last row.
function CardRows(p: { items: Machine[]; columns: number; width: number }) {
  const rows = computed(() => {
    const items = p.items;
    const count = p.columns;
    const result: Machine[][] = [];
    for (let i = 0; i < items.length; i += count) result.push(items.slice(i, i + count));
    return result;
  });
  return (
    <List
      viewport="parent"
      each={rows()}
      estimatedItemSize={158}
      keyExtractor={(items) => items[0].connection_id}
    >
      {(items, index) => (
        <View
          style={{
            flexDirection: "row",
            gap: 16,
            paddingBottom: index() + 1 === rows().length ? 0 : 16,
          }}
        >
          <Each of={items()} key={(item) => item.connection_id}>
            {(item) => <ConnectionCard item={item()} width={p.width} />}
          </Each>
        </View>
      )}
    </List>
  );
}

function CardGroup(p: {
  title: string;
  members: Machine[];
  columns: number;
  width: number;
  open: boolean;
  toggle: () => void;
}) {
  const online = () => p.members.filter(item => item.connected).length;
  const header = (
    <View testID={"grid-group-" + p.title}
      style={{ ...row, gap: 8, borderRadius: 8, paddingRight: 5 }}
      hoverStyle={{ backgroundColor: c().hover }}>
      <View testID={"group-" + p.title} role="button"
        accessibilityLabel={groupTitle(p.title)} accessibilityState={{ expanded: p.open }}
        onPress={() => p.toggle()}
        style={{ ...row, ...fill, height: 38, gap: 8, paddingHorizontal: 5, cursor: "pointer" }}>
        <Chevron open={p.open} />
        <Icon name="folder" size={16} color={p.open ? c().accent : c().text} />
        <Text numberOfLines={1} style={{ fontSize: 14, fontWeight: "600", color: c().fg, flexShrink: 1 }}>
          {groupTitle(p.title)}
        </Text>
        <Badge text={String(p.members.length)} />
        {online() ? <Text style={{ ...label(), color: c().good }}>{online() + " 在线"}</Text> : null}
        <View style={{ flex: 1, height: 1, backgroundColor: c().subtle, marginLeft: 4 }} />
      </View>
      <Button compact icon="plus" iconOnly={p.members.length > 0}
        text="添加到此组" id={"add-to-" + p.title} click={() => edit(undefined, p.title)} />
    </View>
  );
  return (
    <View>
      <GroupMenu title={p.title} trigger={header} />
      <Collapsible open={p.open} reveal content={
        <View style={{ paddingTop: 8, paddingBottom: 6 }}>
          {p.members.length
            ? <CardRows items={p.members} columns={p.columns} width={p.width} />
            : <Text style={{ ...label(), paddingLeft: 28 }}>此分组暂无连接</Text>}
        </View>
      } />
    </View>
  );
}

// Only the grid folds. Searching temporarily reveals matches and clearing
// the query restores the user's previous layout, even after a refresh.
function GroupedCards(p: { columns: number; width: number }) {
  const searchFolds = signal<string[]>([]);
  const folds = () => query().trim() ? searchFolds : foldedCards;
  effect(() => { query(); searchFolds.set([]); });
  const closed = computed(() => new Set(query().trim() ? searchFolds() : foldedCards()));
  const allClosed = () => groups().every(([title]) => closed().has(title));
  function toggleAll() {
    folds().set(allClosed() ? [] : groups().map(([title]) => title));
  }
  return (
    <View style={{ gap: 10 }}>
      <GroupMenu trigger={
        <View testID="group-all" style={{ ...row, gap: 8 }}>
          <Text style={{ ...heading(), fontSize: 15 }}>连接分组</Text>
          <Badge text={String(groups().length)} />
          <View style={fill} />
          {groups().length
            ? <Button compact id="groups-toggle" text={allClosed() ? "全部展开" : "全部收起"}
                icon={allClosed() ? "down" : "up"} click={toggleAll} />
            : null}
          <Button compact id="add-group" text="新建分组" icon="plus" kind="accent" click={() => openGroup("create")} />
        </View>
      } />
      <Each of={groups()} key={group => group[0]}>
        {group => <CardGroup title={group()[0]} members={group()[1]} columns={p.columns} width={p.width}
          open={!closed().has(group()[0])} toggle={() => toggleGroup(group()[0], folds())} />}
      </Each>
      {!groups().length
        ? <Empty icon="server" title={query() ? "没有匹配的连接" : "暂无连接"}
            hint={machines().length ? "试试其他主机名或分组" : "添加连接或新建分组后，它们会显示在这里。"} />
        : null}
    </View>
  );
}

export function Dashboard() {
  let scroll: ScrollRef;
  const top = () => scroll?.scrollTo({ y: 0, animated: false });
  function togglePanel() {
    topologyOpen.set(!topologyOpen());
  }
  const width = signal(860);
  const columns = computed(() => Math.max(1, Math.min(4, Math.floor((width() - 40 + 16) / 320))));
  const cardWidth = () => Math.floor((Math.max(0, width() - 40) - 16 * (columns() - 1)) / columns());
  const count = () => groups().reduce((n, g) => n + g[1].length, 0);
  const online = () => groups().reduce((n, g) => n + g[1].filter(m => m.connected).length, 0);
  return (
    <View style={fill} onLayout={({ bounds }) => width.set(bounds.size.width)}>
      <View
        style={{
          ...row,
          height: 55,
          paddingHorizontal: 20,
          gap: 10,
          borderBottomWidth: 1,
          borderColor: c().subtle,
        }}
      >
        <Icon name="server" color={c().accent} size={18} />
        <Text style={heading()}>全部连接</Text>
        {width() >= 860
          ? <Text style={label()}>{count() + " 个连接 · " + online() + " 在线"}</Text>
          : <Badge text={String(count())} />}
        <View style={{ ...fill, paddingHorizontal: 6 }}>
          <View style={{ width: "100%", maxWidth: 310 }}>
            <ConnectionSearch value={query()} change={value => {
              query.set(value);
              if (!topologyOpen()) top();
            }} />
          </View>
        </View>
        <Button id="graph-pick" text="选择连接" icon="search" compact kind="accent" click={chooseConnection} />
        <Button id="toggle-topology" text={topologyOpen() ? "返回连接列表" : "仪表盘"} compact
          icon={topologyOpen() ? "up" : "cable"} kind={topologyOpen() ? "accent" : "plain"}
          click={togglePanel} />
        <Button text="添加连接" compact icon="plus" id="add" kind="primary" click={() => edit()} />
        <Button
          text="刷新连接"
          iconOnly
          compact
          icon="reboot"
          click={() => action("refresh", refresh)}
        />
        <ThemeButton />
      </View>
      <If
        when={topologyOpen()}
        else={
          <Scroll ref={scroll} smoothWheel testID="connection-grid" style={fill} contentStyle={{ padding: 20, gap: 20 }}>
            <View
              style={{
                ...row,
                gap: 12,
                padding: 16,
                borderRadius: 14,
                backgroundColor: c().tile,
                borderWidth: 1,
                borderColor: c().subtle,
              }}
            >
              <View
                style={{ ...center, width: 40, height: 40, borderRadius: 9, backgroundColor: c().brand }}
              >
                <Icon name="laptop" size={21} color={c().ink} />
              </View>
              <View style={{ ...fill, gap: 3 }}>
                <Text style={{ ...heading(), fontSize: 15 }}>本机监控</Text>
                <Text numberOfLines={1} style={{ fontSize: 11.5, color: c().muted }}>
                  查看这台电脑的 CPU / 内存 / 磁盘 / 网络（无需连接）
                </Text>
              </View>
              <Button
                text="查看监控"
                id="local-monitor"
                kind="accent"
                icon="monitor"
                click={() => visit("监控", "")}
              />
            </View>
            <GroupedCards columns={columns()} width={cardWidth()} />
          </Scroll>
        }
      >
        <Topology />
      </If>
    </View>
  );
}
