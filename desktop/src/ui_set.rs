// The compiler and native host must expose the same components. Keep the
// rest of the optional menu family out of the desktop release.
pub const CONNECTION_CONTROLS: nsh_base::parts::Part = |registry| {
    registry
        .register::<nsh_base::Collapsible>()
        .register::<nsh_base::ContextMenu>()
        .register::<nsh_base::MenuItem>();
};
