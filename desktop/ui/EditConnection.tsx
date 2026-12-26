import { Scroll, Text, View } from "nsh";
import { Button, Divider, Field } from "./Controls";
import { card, colors as c, fill, heading, label, row } from "./theme";
import {
  action,
  call,
  closeTab,
  confirm,
  type Draft,
  editor,
  notice, machine, namedGroups, groupTitle, fileOnly,
  refresh,
  resetFilters, ungrouped,
  removeConnection,
  visit,
} from "./workspace";

function DraftField(p: { field: keyof Draft; title: string; hint?: string; secret?: boolean }) {
  return (
    <View style={{ gap: 6 }}>
      <Text style={label()}>{p.title}</Text>
      <Field
        id={"edit-" + p.field}
        value={editor()?.[p.field] || ""}
        hint={p.hint || ""}
        masked={p.secret}
        change={(v) => {
          const cur = editor();
          if (cur) editor.set({ ...cur, [p.field]: v });
        }}
      />
    </View>
  );
}

export function EditConnection() {
  const savedPassword=()=>!!(editor()?.id&&machine(editor()!.id)?.has_password);
  const isFtp=()=>["FTP","FTPS"].includes(editor()?.protocol||"");
  const sshMode=(mode:string)=>["SSH","SFTP","Git"].includes(mode);
  const modes=()=>editor()?.id
    ? (fileOnly(editor()!.id)?[editor()!.protocol]:["SSH","SFTP","Git","ADB"])
    : ["SSH","SFTP","FTP","FTPS","Git","ADB"];
  function save() {
    action("save", async () => {
      const draft=editor()!;
      const tags=draft.tags.split(",").map(x=>x.trim()).filter(x=>x&&!["open:git","open:sftp"].includes(x));
      if(draft.protocol==="Git"||draft.protocol==="SFTP")tags.push("open:"+draft.protocol.toLowerCase());
      if(isFtp() && !draft.id && !draft.password)throw Error("请输入 FTP 口令");
      const id = await call<string>("save",{...draft,protocol:sshMode(draft.protocol)?"SSH":draft.protocol,tags:tags.join(", ")});
      closeTab(id);
      editor.set(null);
      await refresh();
      resetFilters(draft.folder.trim() || ungrouped);
      visit("连接", id);
    });
  }
  function remove() {
    if (confirm() !== "remove") {
      confirm.set("remove");
      return;
    }
    const id = editor()!.id;
    removeConnection(id);
  }
  return (
    <Scroll smoothWheel testID="edit-page" style={fill} contentStyle={{ padding: 24 }}>
      <View style={{ ...card(), padding: 22, gap: 14 }}>
        <View style={{ ...row, gap: 5, flexWrap:"wrap" }}>
          <Text style={{ ...heading(), flex: 1 }}>{editor()?.id ? "编辑连接" : "新建连接"}</Text>
          <Each of={modes()} key={(mode) => mode}>
            {(mode) => (
              <Button
                id={"protocol-" + mode()}
                compact
                text={mode()}
                kind={editor()?.protocol === mode() ? "accent" : "plain"}
                click={() => {
                  const m = mode();
                  if (editor()?.protocol !== m) {
                    editor.set({
                      ...editor()!,
                      protocol: m,
                      ...(sshMode(m) && sshMode(editor()!.protocol) ? {} : {
                        port: m === "ADB" ? "5555" : sshMode(m) ? "22" : "21",
                        password: "",
                        key: "",
                        passphrase: "",
                        auth: "password",
                      }),
                    });
                  }
                }}
              />
            )}
          </Each>
        </View>
        <Divider />
        <View style={{ ...row, gap: 14 }}>
          <View style={fill}>
            <DraftField field="name" title="连接名称" />
          </View>
          <View style={fill}>
            <DraftField field="folder" title="分组" />
          </View>
        </View>
        <View style={{ ...row, gap: 14 }}>
          <View style={fill}>
            <DraftField field="host" title="主机地址" />
          </View>
          <View style={{ width: 112 }}>
            <DraftField field="port" title="端口" />
          </View>
        </View>
        <If when={namedGroups().length > 0}>
          <View style={{ ...row, flexWrap: "wrap", gap: 5 }}>
            <Text style={label()}>选择分组</Text>
            <Each of={namedGroups()} key={(g) => g}>
              {(g) => (
                <Button
                  compact
                  text={groupTitle(g())}
                  kind={editor()?.folder === g() ? "accent" : "plain"}
                  click={() => editor.set({ ...editor()!, folder: g() })}
                />
              )}
            </Each>
          </View>
        </If>
        <If when={editor()?.protocol === "Git"}>
          <Text style={label()}>Git 走 SSH，使用服务器账号和仓库路径，不要求远程终端。</Text>
        </If>
        <If when={editor()?.protocol === "SFTP"}>
          <Text style={label()}>SFTP 走 SSH，打开连接后直接进入文件管理。</Text>
        </If>
        <If
          when={isFtp()}
          else={
            <If
              when={editor()?.protocol !== "ADB"}
              else={
                <View style={{ gap: 12 }}>
                  <DraftField field="address" title="无线调试配对地址" hint="主机:配对端口" />
                  <DraftField field="code" title="配对码" secret />
                  <Button
                    text="配对设备"
                    icon="phone"
                    kind="accent"
                    click={() =>
                      action("pair", async () => {
                        await call("pair", { address: editor()?.address, code: editor()?.code });
                        if (editor()) editor.set({ ...editor()!, code: "" });
                        notice.set("配对成功");
                      })}
                  />
                </View>
              }
            >
              <View style={{ gap: 12 }}>
                <DraftField field="username" title="用户名" />
                <View style={{ ...row, gap: 8 }}>
                  <Button
                    id="auth-password"
                    text="密码"
                    icon="lock"
                    kind={editor()?.auth === "password" ? "accent" : "plain"}
                    click={() => editor.set({ ...editor()!, auth: "password" })}
                  />
                  <Button
                    id="auth-publickey"
                    text="私钥"
                    icon="key"
                    kind={editor()?.auth === "publickey" ? "accent" : "plain"}
                    click={() => editor.set({ ...editor()!, auth: "publickey" })}
                  />
                  <Button
                    id="auth-agent"
                    text="SSH Agent"
                    kind={editor()?.auth === "agent" ? "accent" : "plain"}
                    click={() => editor.set({ ...editor()!, auth: "agent" })}
                  />
                </View>
                <If when={editor()?.auth === "password"}>
                  <DraftField
                    field="password"
                    title="密码"
                    hint={savedPassword() ? "已保存密码，留空不修改" : "尚未保存密码，请输入 SSH 密码"}
                    secret
                  />
                </If>
                <If when={editor()?.auth !== "agent" && editor()?.auth !== "password"}>
                  <View style={{ gap: 12 }}>
                    <DraftField
                      field="key"
                      title="私钥路径"
                      hint={editor()?.id ? "留空保留原路径" : "本机私钥路径"}
                    />
                    <DraftField field="passphrase" title="私钥口令" secret />
                  </View>
                </If>
              </View>
            </If>
          }
        >
          <View style={{ gap: 12 }}>
            <Text style={{ ...label(), color: editor()?.protocol === "FTP" ? c().danger : c().text }}>
              {editor()?.protocol === "FTP" ? "FTP 不加密账号、密码和文件，建议改用 FTPS 或 SFTP。" : "显式 FTPS · AUTH TLS · 校验服务器证书"}
            </Text>
            <DraftField field="username" title="用户名" />
            <DraftField field="password" title="口令" hint={savedPassword() ? "已保存口令，留空不修改" : "请输入 FTP 口令"} secret />
          </View>
        </If>
        <DraftField field="tags" title="标签" hint="逗号分隔，如 platform:ios 或 jump:跳板连接名" />
        <DraftField field="description" title="备注" />
        <Divider />
        <View style={{ ...row, gap: 10 }}>
          <If when={!!editor()?.id}>
            <Button
              text={confirm() === "remove" ? "确认移除连接" : "移除"}
              icon="trash"
              kind="danger"
              click={remove}
            />
          </If>
          <View style={fill} />
          <Button
            text="取消"
            id="cancel-edit"
            click={() => {
              editor.set(null);
              confirm.set("");
            }}
          />
          <Button text="保存" id="save-edit" kind="primary" click={save} />
        </View>
      </View>
    </Scroll>
  );
}
