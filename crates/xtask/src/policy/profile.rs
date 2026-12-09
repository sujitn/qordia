//! The configuration profile for macOS, which sets Qordia's managed preferences.

use serde_json::Value;

use super::{GENERATED, Setting, xml};

/// How far the configuration profile indents a setting.
const INDENT: &str = "\t\t\t\t\t\t\t\t";

/// A configuration profile that forces every setting, as Apple documents for managed
/// preferences (`com.apple.ManagedClient.preferences`).
pub(super) fn mobileconfig(settings: &[Setting], domain: &str) -> String {
    let values: Vec<String> = settings
        .iter()
        .map(|s| format!("{INDENT}<key>{}</key>\n{}", s.name, plist(&s.example)))
        .collect();
    let values = values.concat();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<!-- {GENERATED} A sample: keep the settings you set, with your values, and give the profile your own identifiers and UUIDs. -->
<plist version="1.0">
<dict>
	<key>PayloadContent</key>
	<array>
		<dict>
			<key>PayloadContent</key>
			<dict>
				<key>{domain}</key>
				<dict>
					<key>Forced</key>
					<array>
						<dict>
							<key>mcx_preference_settings</key>
							<dict>
{values}							</dict>
						</dict>
					</array>
				</dict>
			</dict>
			<key>PayloadDisplayName</key>
			<string>Qordia policy</string>
			<key>PayloadIdentifier</key>
			<string>{domain}.policy.preferences</string>
			<key>PayloadType</key>
			<string>com.apple.ManagedClient.preferences</string>
			<key>PayloadUUID</key>
			<string>5D3B1E0A-7C42-4F8E-9B61-2A4D8C0E6F13</string>
			<key>PayloadVersion</key>
			<integer>1</integer>
		</dict>
	</array>
	<key>PayloadDisplayName</key>
	<string>Qordia policy</string>
	<key>PayloadIdentifier</key>
	<string>{domain}.policy</string>
	<key>PayloadScope</key>
	<string>System</string>
	<key>PayloadType</key>
	<string>Configuration</string>
	<key>PayloadUUID</key>
	<string>8A6F2C94-1E3B-4D7A-A5C0-9F8E7D6B5A41</string>
	<key>PayloadVersion</key>
	<integer>1</integer>
</dict>
</plist>
"#
    )
}

/// `value` as the property-list element of a setting: a boolean, a number, a string, or an array
/// of strings, which is all the schema's settings hold.
fn plist(value: &Value) -> String {
    let scalar = |value: &Value, tabs: &str| match value {
        Value::Bool(true) => format!("{tabs}<true/>\n"),
        Value::Bool(false) => format!("{tabs}<false/>\n"),
        Value::Number(number) => format!("{tabs}<integer>{number}</integer>\n"),
        other => format!(
            "{tabs}<string>{}</string>\n",
            xml(other.as_str().unwrap_or_default())
        ),
    };
    let Value::Array(items) = value else {
        return scalar(value, INDENT);
    };
    let inner = format!("{INDENT}\t");
    let items: Vec<String> = items.iter().map(|item| scalar(item, &inner)).collect();
    format!("{INDENT}<array>\n{}{INDENT}</array>\n", items.concat())
}
