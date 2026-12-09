//! The ADMX and en-US ADML for Group Policy and Intune, and on Windows their check against
//! Microsoft's schemas in `crates/xtask/admx/`.

#[cfg(windows)]
use std::path::Path;

use super::{GENERATED, Kind, Setting, xml};
#[cfg(windows)]
use crate::failure::{Failure, Result};
#[cfg(windows)]
use crate::process;

pub(super) const ADMX: &str = "policy/Qordia.admx";
/// Group Policy looks for an ADML in a folder named for its language.
pub(super) const ADML: &str = "policy/en-US/Qordia.adml";
/// Where Group Policy writes the settings, under HKLM and HKCU.
pub(super) const KEY: &str = r"Software\Policies\Qordia";
const XMLNS: &str = "http://schemas.microsoft.com/GroupPolicy/2006/07/PolicyDefinitions";
/// A flag's values: 1 when enabled, 0 when disabled.
const FLAG: &str = "      <enabledValue>\n        <decimal value=\"1\" />\n      </enabledValue>\n      <disabledValue>\n        <decimal value=\"0\" />\n      </disabledValue>\n";
/// The mark beside a list's subkey: 1 while the list is set, and gone when it is disabled. Group
/// Policy empties the subkey either way, so only the mark tells an empty list from none.
const LISTED: &str = "      <enabledValue>\n        <decimal value=\"1\" />\n      </enabledValue>\n      <disabledValue>\n        <delete />\n      </disabledValue>\n";

pub(super) fn admx(settings: &[Setting]) -> String {
    let policies: Vec<String> = settings.iter().map(policy).collect();
    let policies = policies.concat();
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!-- {GENERATED} -->
<policyDefinitions xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" revision="1.0" schemaVersion="1.0" xmlns="{XMLNS}">
  <policyNamespaces>
    <target prefix="qordia" namespace="Qordia.Policies.Qordia" />
  </policyNamespaces>
  <resources minRequiredRevision="1.0" />
  <supportedOn>
    <definitions>
      <definition name="SUPPORTED_Qordia" displayName="$(string.SUPPORTED_Qordia)" />
    </definitions>
  </supportedOn>
  <categories>
    <category name="Qordia" displayName="$(string.Qordia)" />
  </categories>
  <policies>
{policies}  </policies>
</policyDefinitions>
"#
    )
}

/// One `<policy>` under [`KEY`]: for the computer only when it grants, else for both the computer
/// and the user.
fn policy(setting: &Setting) -> String {
    let name = &setting.name;
    let extra = match setting.kind {
        Kind::Flag => format!(r#"valueName="{name}""#),
        Kind::List => format!(r#"valueName="{name}" presentation="$(presentation.{name})""#),
        Kind::Text | Kind::Choice(_) | Kind::Number(..) => {
            format!(r#"presentation="$(presentation.{name})""#)
        }
    };
    let body = match &setting.kind {
        Kind::Flag => FLAG.to_owned(),
        Kind::Text => elements(&format!(
            r#"<text id="{name}" valueName="{name}" required="true" />"#
        )),
        Kind::List => {
            let list = format!(r#"<list id="{name}" key="{KEY}\{name}" valuePrefix="" />"#);
            format!("{LISTED}{}", elements(&list))
        }
        Kind::Choice(values) => choice(name, values),
        Kind::Number(min, max) => elements(&format!(
            r#"<decimal id="{name}" valueName="{name}" required="true" minValue="{min}" maxValue="{max}" />"#
        )),
    };
    let class = if setting.machine_only {
        "Machine"
    } else {
        "Both"
    };
    format!(
        "    <policy name=\"{name}\" class=\"{class}\" displayName=\"$(string.{name})\" explainText=\"$(string.{name}_Explain)\" key=\"{KEY}\" {extra}>\n      <parentCategory ref=\"Qordia\" />\n      <supportedOn ref=\"SUPPORTED_Qordia\" />\n{body}    </policy>\n"
    )
}

fn choice(name: &str, values: &[String]) -> String {
    let items: Vec<String> = values
        .iter()
        .map(|value| {
            format!(
                "\n          <item displayName=\"$(string.{name}_{value})\">\n            <value>\n              <string>{}</string>\n            </value>\n          </item>",
                xml(value)
            )
        })
        .collect();
    elements(&format!(
        "<enum id=\"{name}\" valueName=\"{name}\" required=\"true\">{}\n        </enum>",
        items.concat()
    ))
}

fn elements(element: &str) -> String {
    format!("      <elements>\n        {element}\n      </elements>\n")
}

pub(super) fn adml(settings: &[Setting]) -> String {
    let mut strings = vec![
        string("Qordia", "Qordia"),
        string("SUPPORTED_Qordia", "Qordia"),
    ];
    for setting in settings {
        let name = &setting.name;
        strings.push(string(name, &setting.title));
        strings.push(string(&format!("{name}_Explain"), &setting.description));
        if let Kind::Choice(values) = &setting.kind {
            strings.extend(values.iter().map(|v| string(&format!("{name}_{v}"), v)));
        }
    }
    let presentations: Vec<String> = settings.iter().filter_map(presentation).collect();
    let (strings, presentations) = (strings.concat(), presentations.concat());
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!-- {GENERATED} -->
<policyDefinitionResources xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" revision="1.0" schemaVersion="1.0" xmlns="{XMLNS}">
  <displayName>Qordia</displayName>
  <description>Policy settings for Qordia desks.</description>
  <resources>
    <stringTable>
{strings}    </stringTable>
    <presentationTable>
{presentations}    </presentationTable>
  </resources>
</policyDefinitionResources>
"#
    )
}

fn string(id: &str, text: &str) -> String {
    format!("      <string id=\"{id}\">{}</string>\n", xml(text))
}

/// The `<presentation>` of a setting IT types or picks a value for. A flag has none.
fn presentation(setting: &Setting) -> Option<String> {
    let (name, title) = (&setting.name, xml(&setting.title));
    let control = match setting.kind {
        Kind::Flag => return None,
        Kind::Text => format!(r#"<textBox refId="{name}"><label>{title}</label></textBox>"#),
        Kind::List => format!(r#"<listBox refId="{name}">{title}</listBox>"#),
        Kind::Choice(_) => {
            format!(r#"<dropdownList refId="{name}" noSort="true">{title}</dropdownList>"#)
        }
        Kind::Number(..) => format!(r#"<decimalTextBox refId="{name}">{title}</decimalTextBox>"#),
    };
    Some(format!(
        "      <presentation id=\"{name}\">{control}</presentation>\n"
    ))
}

/// What Microsoft's schemas find wrong with the ADMX and ADML, one problem per line. Windows has
/// no command-line check of its own, so .NET's validator reads them, on Windows only: CI checks
/// them on its Windows runner.
#[cfg(windows)]
pub(crate) fn invalid(root: &Path) -> Result<Vec<String>> {
    let schemas = root.join("crates/xtask/admx/PolicyDefinitionFiles.xsd");
    let schemas = format!("'{}'", schemas.display().to_string().replace('\'', "''"));
    let files = [ADMX, ADML].map(|file| format!("'{file}'")).join(", ");
    let script = VALIDATE
        .replace("@XMLNS@", XMLNS)
        .replace("@SCHEMAS@", &schemas)
        .replace("@FILES@", &files);
    let args = ["-NoProfile", "-NonInteractive", "-Command", &script];
    // PowerShell prints why it failed; the script in the error would bury that.
    let output = process::capture("powershell.exe", &args, root).map_err(|_| {
        Failure::new("PowerShell could not check the ADMX and ADML against Microsoft's schemas")
    })?;
    Ok(output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect())
}

/// The PowerShell that validates `@FILES@` against `@SCHEMAS@`, with `@XMLNS@` to fill in. It runs
/// in the repo's root, so problems name the files as given.
#[cfg(windows)]
const VALIDATE: &str = r#"$ErrorActionPreference = 'Stop'
$set = New-Object System.Xml.Schema.XmlSchemaSet
$set.XmlResolver = New-Object System.Xml.XmlUrlResolver
$null = $set.Add('@XMLNS@', @SCHEMAS@)
$set.Compile()
$global:problems = New-Object System.Collections.Generic.List[string]
$settings = New-Object System.Xml.XmlReaderSettings
$settings.ValidationType = [System.Xml.ValidationType]::Schema
$settings.ValidationFlags = $settings.ValidationFlags -bor [System.Xml.Schema.XmlSchemaValidationFlags]::ReportValidationWarnings
$settings.Schemas = $set
$settings.add_ValidationEventHandler({ param($sender, $e) $global:problems.Add("$($global:file), line $($e.Exception.LineNumber): $($e.Message)") })
foreach ($global:file in @(@FILES@)) {
  $reader = [System.Xml.XmlReader]::Create((Join-Path (Get-Location) $global:file), $settings)
  try { while ($reader.Read()) {} } finally { $reader.Close() }
}
$global:problems
"#;
