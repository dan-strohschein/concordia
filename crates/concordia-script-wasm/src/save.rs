//! The `concordia:game/save` imports (M21 21.26): each call is converted to the protocol's save
//! command, checked like the guest SDK checks it and kept with the run's output; `concordia-script`
//! stages it with the rest. Nothing touches a file here.

use concordia_script::protocol::Command;
use concordia_script::protocol::report::ReportOp;
use concordia_script::protocol::save::{SaveData, SaveFormat, SaveOp, UserSettings};

use crate::bindings::concordia::game::save as w;

impl crate::backend::RunState {
    /// Checks and keeps `op`.
    fn push_save(&mut self, op: Result<SaveOp, String>) -> Result<(), String> {
        self.count_out();
        let op = op?;
        op.check()?;
        self.saves.push(Command::Save(op));
        Ok(())
    }
}

impl w::Host for crate::backend::RunState {
    fn write(&mut self, slot: String, user: u32, data: w::SaveData) -> Result<(), String> {
        let data = SaveData {
            format: format(data.format),
            bytes: data.bytes,
        };
        self.push_save(Ok(SaveOp::Write { slot, user, data }))
    }

    fn delete(&mut self, slot: String, user: u32) -> Result<(), String> {
        self.push_save(Ok(SaveOp::Delete { slot, user }))
    }

    fn write_settings(&mut self, settings: String) -> Result<(), String> {
        let op = serde_json::from_str::<UserSettings>(&settings)
            .map(|s| SaveOp::WriteSettings(Box::new(s)))
            .map_err(|e| format!("settings: {e}"));
        self.push_save(op)
    }

    fn report_dir(&mut self, path: String) -> Result<(), String> {
        self.push_save(Ok(SaveOp::Report(ReportOp::MakeDir { path })))
    }

    fn report_write(&mut self, path: String, bytes: Vec<u8>) -> Result<(), String> {
        self.push_save(Ok(SaveOp::Report(ReportOp::Write { path, bytes })))
    }

    fn report_copy(&mut self, from: String, to: String) -> Result<(), String> {
        self.push_save(Ok(SaveOp::Report(ReportOp::Copy { from, to })))
    }

    fn report_capture(&mut self, path: String) -> Result<(), String> {
        self.push_save(Ok(SaveOp::Report(ReportOp::Capture { path })))
    }

    fn apply_settings(&mut self, settings: String) -> Result<(), String> {
        self.count_out();
        let settings = serde_json::from_str::<UserSettings>(&settings)
            .map_err(|e| format!("settings: {e}"))?;
        settings.check()?;
        self.saves.push(Command::ApplySettings(Box::new(settings)));
        Ok(())
    }
}

fn format(f: w::SaveFormat) -> SaveFormat {
    match f {
        w::SaveFormat::Json => SaveFormat::Json,
        w::SaveFormat::Ron => SaveFormat::Ron,
        w::SaveFormat::Text => SaveFormat::Text,
        w::SaveFormat::Bytes => SaveFormat::Bytes,
    }
}
