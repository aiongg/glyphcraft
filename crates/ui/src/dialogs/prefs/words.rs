//! The words of Settings in the window with places.

craft::ui::words! {
    /// The words of the window, its sections, groups, rows and choices.
    pub struct PrefsWords {
        title: "glyphcraftPrefs.title" = "Settings";
        /// The window's name on Windows and Linux.
        title_pc: "glyphcraftPrefs.titlePc" = "Preferences";
        find: "glyphcraftPrefs.find" = "Find setting";
        nothing: "glyphcraftPrefs.nothing" = "No matching settings";
        cancel: "glyphcraftPrefs.cancel" = "Cancel";
        ok: "glyphcraftPrefs.ok" = "OK";
        reset: "glyphcraftPrefs.reset" = "Reset";
        reset_section: "glyphcraftPrefs.resetSection" = "Reset Section";
        section: "glyphcraftPrefs.section" = "Section";

        general: "glyphcraftPrefs.general" = "General";
        theme: "glyphcraftPrefs.theme" = "Theme";
        appearance: "glyphcraftPrefs.appearance" = "Appearance";
        canvas: "glyphcraftPrefs.canvas" = "Canvas";
        editing: "glyphcraftPrefs.editing" = "Editing";
        export: "glyphcraftPrefs.export" = "Export";
        keys: "glyphcraftPrefs.keys" = "Keyboard Shortcuts";
        sample_texts: "glyphcraftPrefs.sampleTexts" = "Sample Texts";
        word_lists: "glyphcraftPrefs.wordLists" = "Word Lists";
        languages: "glyphcraftPrefs.languages" = "Languages";
        devices: "glyphcraftPrefs.devices" = "Device Preview";
        agents: "glyphcraftPrefs.agents" = "AI Agents";
        extensions: "glyphcraftPrefs.extensions" = "Extensions";

        let_agents: "glyphcraftPrefs.letAgents" = "Let AI agents use this window";
        let_agents_help: "glyphcraftPrefs.letAgentsHelp" = "Agents on this computer can see this window and read and change the fonts open in it.";
        agents_port_help: "glyphcraftPrefs.agentsPortHelp" = "Automatic picks a free port; AI apps find it by themselves.";
        agents_choose: "glyphcraftPrefs.agentsChoose" = "Choose Folder…";

        browser: "glyphcraftPrefs.browser" = "Preview in a browser";
        show_devices: "glyphcraftPrefs.showDevices" = "Show on other devices";
        same_network: "glyphcraftPrefs.sameNetwork" = "Only devices in the same network that you allow here.";
        address: "glyphcraftPrefs.address" = "Address";
        copy_address: "glyphcraftPrefs.copyAddress" = "Copy Address";
        waiting: "glyphcraftPrefs.waiting" = "Waiting";
        allow: "glyphcraftPrefs.allow" = "Allow";
        allowed: "glyphcraftPrefs.allowed" = "Allowed devices";
        remove_devices: "glyphcraftPrefs.removeDevices" = "Remove All";
        remove_device: "glyphcraftPrefs.removeDevice" = "Remove Device";
        on_computer: "glyphcraftPrefs.onComputer" = "On this computer";
        installed: "glyphcraftPrefs.installed" = "Installed";
        manager: "glyphcraftPrefs.manager" = "Extension Manager…";
        scripts_folder: "glyphcraftPrefs.scriptsFolder" = "Scripts folder";
        modules_folder: "glyphcraftPrefs.modulesFolder" = "Modules folder";
        show_folder: "glyphcraftPrefs.showFolder" = "Show Folder";
        log_terminal: "glyphcraftPrefs.logTerminal" = "Log to the terminal";
        sources: "glyphcraftPrefs.sources" = "Sources";
        no_sources: "glyphcraftPrefs.noSources" = "No sources";
        source_field: "glyphcraftPrefs.sourceField" = "Web address or path of a source";
        add_source: "glyphcraftPrefs.addSource" = "Add Source";
        read_sources: "glyphcraftPrefs.readSources" = "Read Sources Again";
        remove_source: "glyphcraftPrefs.removeSource" = "Remove Source";
        changed: "glyphcraftPrefs.changed" = "Changed";
        /// `{command}`: the name of a command.
        lost_shortcut: template "glyphcraftPrefs.lostShortcut" = "{command} used that shortcut and has none now.";
        /// `{commands}`: the names of several commands.
        lost_shortcuts: template "glyphcraftPrefs.lostShortcuts" = "{commands} used that shortcut and have none now.";

        app: "glyphcraftPrefs.app" = "App";
        formats: "glyphcraftPrefs.formats" = "Opening other formats";
        saving: "glyphcraftPrefs.saving" = "Saving";
        support: "glyphcraftPrefs.support" = "Support";
        look: "glyphcraftPrefs.look" = "Look";
        more_themes: "glyphcraftPrefs.moreThemes" = "More themes";
        interface: "glyphcraftPrefs.interface" = "Interface";
        display: "glyphcraftPrefs.display" = "Display";
        colors: "glyphcraftPrefs.colors" = "Colors";
        dragging: "glyphcraftPrefs.dragging" = "Dragging";
        linked: "glyphcraftPrefs.linked" = "Nodes can be linked to";
        spacing_auto: "glyphcraftPrefs.spacingAuto" = "Automatic spacing";
        hinting: "glyphcraftPrefs.hinting" = "Hinting";
        test_fonts: "glyphcraftPrefs.testFonts" = "Test fonts";

        language: "glyphcraftPrefs.language" = "Language";
        start_screen: "glyphcraftPrefs.startScreen" = "Start screen at launch";
        glyph_names: "glyphcraftPrefs.glyphNames" = "Glyph names";
        glyph_names_help: "glyphcraftPrefs.glyphNamesHelp" = "Names in OTF and TTF files. UFO and Designspace files keep their names.";
        components: "glyphcraftPrefs.components" = "Component positions";
        components_help: "glyphcraftPrefs.componentsHelp" = "Automatic: anchors place the accents. As in the file: every component stays where the file has it.";
        versions: "glyphcraftPrefs.versions" = "Keep earlier versions";
        versions_help: "glyphcraftPrefs.versionsHelp" = "Every save keeps the state before it. Browse Versions lists them.";
        versions_note: "glyphcraftPrefs.versionsNote" = "Closing a font then saves without asking.";
        compress: "glyphcraftPrefs.compress" = "Compress files";
        crash: "glyphcraftPrefs.crash" = "Crash reports";
        crash_value: "glyphcraftPrefs.crashValue" = "Stay on this computer";
        all_settings: "glyphcraftPrefs.allSettings" = "All settings";
        edit_as_text: "glyphcraftPrefs.editAsText" = "Edit as Text…";
        window: "glyphcraftPrefs.window" = "Window";
        new_window: "glyphcraftPrefs.newWindow" = "New window design";
        new_window_help: "glyphcraftPrefs.newWindowHelp" = "To go back to the window with panels, turn this off and press OK.";
        mode: "glyphcraftPrefs.mode" = "Mode";
        contrast: "glyphcraftPrefs.contrast" = "Contrast";
        applies: "glyphcraftPrefs.applies" = "Applies to";
        stays_here: "glyphcraftPrefs.staysHere" = "Other apps have no GlyphCraft theme and keep their own.";
        light_theme: "glyphcraftPrefs.lightTheme" = "Light theme";
        dark_theme: "glyphcraftPrefs.darkTheme" = "Dark theme";
        theme_file: "glyphcraftPrefs.themeFile" = "Theme from a file";
        import_theme: "glyphcraftPrefs.importTheme" = "Import Theme…";
        remove_theme: "glyphcraftPrefs.removeTheme" = "Remove Theme";
        text_size: "glyphcraftPrefs.textSize" = "Text size";
        control_spacing: "glyphcraftPrefs.controlSpacing" = "Control spacing";
        motion: "glyphcraftPrefs.motion" = "Motion";
        label_names: "glyphcraftPrefs.labelNames" = "Names of labels";
        // Every place that names a label takes these (`places::shared::labels`).
        label_check: "glyphcraftPrefs.labelCheck" = "To check";
        label_redraw: "glyphcraftPrefs.labelRedraw" = "To redraw";
        label_done: "glyphcraftPrefs.labelDone" = "Done";
        label_blue: "glyphcraftPrefs.labelBlue" = "Blue";
        label_purple: "glyphcraftPrefs.labelPurple" = "Purple";
        node_size: "glyphcraftPrefs.nodeSize" = "Node size";
        node_size_help: "glyphcraftPrefs.nodeSizeHelp" = "Nodes, handles and anchors";
        guides: "glyphcraftPrefs.guides" = "Guides and hints";
        guides_help: "glyphcraftPrefs.guidesHelp" = "Opacity of guides and hints";
        marks: "glyphcraftPrefs.marks" = "Marks at selected anchor";
        paper: "glyphcraftPrefs.paper" = "Paper in dark mode";
        paper_help: "glyphcraftPrefs.paperHelp" = "Canvas and grid of glyphs";
        slow_drag: "glyphcraftPrefs.slowDrag" = "Slow drag";
        slow_drag_help: "glyphcraftPrefs.slowDragHelp" = "Hold Command while dragging a node";
        slow_drag_help_pc: "glyphcraftPrefs.slowDragHelpPc" = "Hold Ctrl while dragging a node";
        suggest: "glyphcraftPrefs.suggest" = "Snap suggestions";
        link_glyph: "glyphcraftPrefs.linkGlyph" = "Glyph guides";
        link_font: "glyphcraftPrefs.linkFont" = "Font guides";
        link_height: "glyphcraftPrefs.linkHeight" = "Height lines";
        link_height_help: "glyphcraftPrefs.linkHeightHelp" = "With their alignment zones";
        method: "glyphcraftPrefs.method" = "Method";
        sidebearings: "glyphcraftPrefs.sidebearings" = "Sidebearings";
        ttfautohint: "glyphcraftPrefs.ttfautohint" = "ttfautohint";
        ttfautohint_help: "glyphcraftPrefs.ttfautohintHelp" = "Exports run only the program chosen here.";
        no_program: "glyphcraftPrefs.noProgram" = "No program chosen";
        choose_program: "glyphcraftPrefs.chooseProgram" = "Choose Program…";
        no_picker: "glyphcraftPrefs.noPicker" = "The file picker could not be shown.";
        install: "glyphcraftPrefs.install" = "Scripts may install fonts";
        install_help: "glyphcraftPrefs.installHelp" = "Scripts and agents limited to certain folders may put test fonts into your font folder.";

        as_system: "glyphcraftPrefs.asSystem" = "As the System";
        readable: "glyphcraftPrefs.readable" = "Readable";
        in_file: "glyphcraftPrefs.inFile" = "As in the File";
        automatic: "glyphcraftPrefs.automatic" = "Automatic";
        never: "glyphcraftPrefs.never" = "Never";
        always: "glyphcraftPrefs.always" = "Always";
        /// `{size}`: a number of megabytes.
        over: template "glyphcraftPrefs.over" = "Over {size} MB";
        /// `{size}`: a number of kilobytes.
        over_kilobytes: template "glyphcraftPrefs.overKilobytes" = "Over {size} KB";
        /// `{size}`: a number of bytes.
        over_bytes: template "glyphcraftPrefs.overBytes" = "Over {size} bytes";
        system: "glyphcraftPrefs.system" = "System";
        light: "glyphcraftPrefs.light" = "Light";
        dark: "glyphcraftPrefs.dark" = "Dark";
        standard: "glyphcraftPrefs.standard" = "Standard";
        high: "glyphcraftPrefs.high" = "High";
        all_apps: "glyphcraftPrefs.allApps" = "All Craft Apps";
        this_app: "glyphcraftPrefs.thisApp" = "GlyphCraft";
        tiny: "glyphcraftPrefs.tiny" = "Tiny";
        small: "glyphcraftPrefs.small" = "Small";
        medium: "glyphcraftPrefs.medium" = "Medium";
        large: "glyphcraftPrefs.large" = "Large";
        compact: "glyphcraftPrefs.compact" = "Compact";
        comfortable: "glyphcraftPrefs.comfortable" = "Comfortable";
        full: "glyphcraftPrefs.full" = "Full";
        reduced: "glyphcraftPrefs.reduced" = "Reduced";
        regular: "glyphcraftPrefs.regular" = "Regular";
        at_once: "glyphcraftPrefs.atOnce" = "At Once";
        on_rest: "glyphcraftPrefs.onRest" = "When the Pointer Rests";
        after_delay: "glyphcraftPrefs.afterDelay" = "After Half a Second";
        optical: "glyphcraftPrefs.optical" = "Optical";
        tight: "glyphcraftPrefs.tight" = "Tight";
        fixed: "glyphcraftPrefs.fixed" = "Fixed";
        off: "glyphcraftPrefs.off" = "Off";
        times: "glyphcraftPrefs.times" = "× slower";
        percent: "glyphcraftPrefs.percent" = "%";
        percent_em: "glyphcraftPrefs.percentEm" = "% of the em";

        color_canvas: "glyphcraftPrefs.colorCanvas" = "Canvas";
        color_outline: "glyphcraftPrefs.colorOutline" = "Outline";
        color_corner: "glyphcraftPrefs.colorCorner" = "Corner nodes";
        color_smooth: "glyphcraftPrefs.colorSmooth" = "Smooth nodes";
        color_height: "glyphcraftPrefs.colorHeight" = "Height lines";
        color_back: "glyphcraftPrefs.colorBack" = "Background";
        color_other: "glyphcraftPrefs.colorOther" = "Other layers";
        /// The captions of the two fields of a group of sample texts.
        group_name: "glyphcraftPrefs.groupName" = "Name";
        per_line: "glyphcraftPrefs.perLine" = "One text per line";
        /// `{color}` and `{set}`: what one color field is called.
        in_set: template "glyphcraftPrefs.inSet" = "{color} ({set})";
    }
}
