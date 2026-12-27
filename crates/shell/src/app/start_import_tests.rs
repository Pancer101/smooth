//! Run in a disposable profile on a Windows desktop.
use super::*;
use windows::Win32::System::Ole::OleInitialize;

#[test]
#[ignore = "requires Windows 11 with pinned apps and a new SMOOTH_HOME"]
fn import_start_from_settings() -> Result<()> {
    use crate::acts::At;
    use smooth_core::start_import::{count, Mode};

    let home = PathBuf::from(std::env::var_os("SMOOTH_HOME").expect("set a new SMOOTH_HOME"));
    assert!(home.is_absolute());
    std::fs::create_dir(&home).unwrap();
    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        OleInitialize(None)?;
    }
    let _queue =
        unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })? };
    let mut cfg = Config::default();
    cfg.general.welcomed = true;
    cfg.general.updates = false;
    cfg.bar.pins = Some(vec!["existing-pin".into()]);
    cfg.bar.start_pins = None;
    cfg.save(&file("config.toml")).unwrap();
    let mut app = App::new(Run { trial: true, hands_off: true, screens: 1 })?;
    let monitor = app.screens[0].m.id;
    app.open(What::Settings(Page::Search), Some(monitor), None);
    app.settle();
    let click = |app: &mut App, matches: fn(&Act) -> bool| {
        let screen = &app.screens[0];
        let (slot, action, from) = [Slot::Pop, Slot::Sheet]
            .into_iter()
            .find_map(|slot| {
                let page = &screen.surface(slot)?.page;
                let p = page.order().into_iter().find(|&p| page.spot(p).is_some_and(|s| matches(&s.act)))?;
                Some((slot, page.spot(p)?.act.clone(), page.place(p)?))
            })
            .expect("missing settings action");
        app.act(action, At { monitor, slot, from, x: from.cx(), y: from.cy() });
        app.settle();
    };
    for mode in [None, Some(Mode::Add), Some(Mode::Replace)] {
        assert!(matches!(app.st.start_import, StartImport::Idle));
        click(&mut app, |a| matches!(a, Act::ImportStart));
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let msg = app.rx.recv_timeout(end.saturating_duration_since(Instant::now())).expect("import worker did not respond");
            if matches!(msg, Msg::StartLayout(..)) {
                app.message(msg);
                app.settle();
                break;
            }
        }
        let StartImport::Ready(pins) = &app.st.start_import else { panic!("no pins returned") };
        let n = count(pins);
        eprintln!("Windows Start returned {n} distinct pins");
        assert!(n > 0 && app.st.cfg.bar.start_pins.is_none());
        match mode {
            None => click(&mut app, |a| matches!(a, Act::CancelStartImport)),
            Some(Mode::Add) => click(&mut app, |a| matches!(a, Act::ApplyStart(Mode::Add))),
            Some(Mode::Replace) => click(&mut app, |a| matches!(a, Act::ApplyStart(Mode::Replace))),
        }
        if let Some(mode) = mode {
            let after = app.st.start_pins();
            let add = matches!(mode, Mode::Add);
            assert_eq!(count(&after), n + usize::from(add));
            assert_eq!(after.contains("existing-pin"), add);
            assert_eq!(app.st.pins(), ["existing-pin"]);
            click(&mut app, |a| matches!(a, Act::UndoStartImport));
        }
        assert!(app.st.cfg.bar.start_pins.is_none());
        assert!(app.st.start_undo.is_none());
        assert_eq!(app.st.pins(), ["existing-pin"]);
    }
    app.leave();
    Ok(())
}
