//! One line of the log as a reader sees it, and as the writer fills it.
//! Readers skip fields they do not know.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn none<T>(v: &Option<T>) -> bool {
    v.is_none()
}

/// Declares [`Record`] and, from the same list, the field table of the schema.
macro_rules! record {
    ($($(#[$m:meta])* $name:ident: $ty:ty => $kind:ident, $otel:literal, $doc:literal;)*) => {
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        pub struct Record {
            $($(#[$m])* pub $name: $ty,)*
        }

        /// (name, kind, place in OpenTelemetry's model, meaning)
        pub const FIELDS: &[(&str, Kind, &str, &str)] = &[
            $((stringify!($name), Kind::$kind, $otel, $doc),)*
        ];
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Number,
    Signed,
    Text,
    Bool,
    Digest,
    Heads,
    Words,
}

/// The last line of one class, as `still.here` names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub seq: u64,
    pub digest: String,
}

record! {
    #[serde(default)] v: u64 => Number, "attribute koval.v", "version of the form; a changed meaning is 2";
    #[serde(default)] class: String => Text, "attribute koval.class", "lasting, refused, ordinary or address";
    #[serde(default)] seq: u64 => Number, "attribute koval.seq", "count inside the class, from 1";
    #[serde(default)] id: String => Text, "attribute log.record.uid (assumed, not checked)", "128 random bits";
    #[serde(default)] time: String => Text, "Timestamp", "UTC, RFC 3339 with milliseconds";
    #[serde(default)] severity: String => Text, "SeverityText; SeverityNumber 9, 13, 17", "info, warn or error";
    #[serde(default)] event: String => Text, "EventName", "what happened";
    #[serde(default, skip_serializing_if = "none")] by: Option<String> => Text, "attribute koval.by", "core, person or root";
    #[serde(default, skip_serializing_if = "none")] person: Option<u64> => Number, "attribute user.id (development)", "internal number of the person who did it";
    #[serde(default, skip_serializing_if = "none")] target: Option<u64> => Number, "attribute koval.target.user.id", "internal number of the person it was done to";
    #[serde(default, skip_serializing_if = "none")] run: Option<String> => Text, "attribute cicd.pipeline.task.run.id (release candidate)", "one run of a plugin";
    #[serde(default, skip_serializing_if = "none")] job: Option<String> => Text, "attribute cicd.pipeline.run.id (release candidate)", "the job";
    #[serde(default, skip_serializing_if = "none")] plugin: Option<String> => Text, "attribute koval.plugin.id", "plugin id";
    #[serde(default, skip_serializing_if = "none")] version: Option<String> => Text, "attribute koval.plugin.version; service.version on server.start", "version of the plugin or the server";
    #[serde(default, skip_serializing_if = "none")] digest: Option<String> => Digest, "attribute koval.plugin.digest", "digest of the plugin file";
    #[serde(default, skip_serializing_if = "none")] permission: Option<String> => Text, "attribute koval.permission", "the permission used or refused";
    #[serde(default, skip_serializing_if = "none")] action: Option<String> => Text, "attribute koval.action", "action of the permission table";
    #[serde(default, skip_serializing_if = "none")] scope: Option<String> => Text, "attribute koval.scope", "own, all or global";
    #[serde(default, skip_serializing_if = "none")] role: Option<String> => Text, "attribute koval.role (user.roles is a list, development)", "the role that decided";
    #[serde(default, skip_serializing_if = "none")] allowed: Option<bool> => Bool, "attribute koval.allowed", "yes or no of a permission decision";
    #[serde(default, skip_serializing_if = "none")] method: Option<String> => Text, "attribute http.request.method (assumed, not checked)", "method of an outgoing request";
    #[serde(default, skip_serializing_if = "none")] what: Option<String> => Text, "attribute koval.what", "which setting, role, key or file; never its value";
    #[serde(default, skip_serializing_if = "none")] key: Option<String> => Text, "attribute koval.key.id", "id of a signing key";
    #[serde(default, skip_serializing_if = "none")] bytes: Option<u64> => Number, "attribute koval.bytes", "size";
    #[serde(default, skip_serializing_if = "none")] sha384: Option<String> => Digest, "attribute koval.content.digest", "digest of what was moved, signed or listed";
    #[serde(default, skip_serializing_if = "none")] ms: Option<u64> => Number, "attribute koval.duration_ms", "duration";
    #[serde(default, skip_serializing_if = "none")] memory: Option<u64> => Number, "attribute koval.memory_bytes", "most memory of a run";
    #[serde(default, skip_serializing_if = "none")] exit: Option<i64> => Signed, "attribute process.exit.code (assumed, not checked)", "exit code";
    #[serde(default, skip_serializing_if = "none")] count: Option<u64> => Number, "attribute koval.count", "how many";
    #[serde(default, skip_serializing_if = "none")] result: Option<String> => Text, "attribute koval.result (cicd.pipeline.result has other values)", "ok, refused or failed";
    #[serde(default, skip_serializing_if = "none")] why: Option<String> => Text, "attribute koval.reason", "reason, from a fixed list";
    #[serde(default, skip_serializing_if = "none")] limit: Option<String> => Text, "attribute koval.limit", "which limit was hit";
    #[serde(default, skip_serializing_if = "none")] act: Option<String> => Text, "attribute koval.act", "dangerous act or stop";
    #[serde(default, skip_serializing_if = "none")] factor: Option<String> => Text, "attribute koval.factor", "computer, phone, root or none";
    #[serde(default, skip_serializing_if = "none")] of: Option<String> => Text, "attribute koval.of", "id of the line this one belongs to";
    #[serde(default, skip_serializing_if = "none")] of_class: Option<String> => Text, "attribute koval.of_class", "class a file or a recovery is about";
    #[serde(default, skip_serializing_if = "none")] file: Option<String> => Text, "attribute koval.file (log.file.name is the collector's)", "name of a file of the log";
    #[serde(default, skip_serializing_if = "none")] first: Option<u64> => Number, "attribute koval.first", "first seq in that file";
    #[serde(default, skip_serializing_if = "none")] grant: Option<u64> => Number, "attribute koval.grant", "number of a code, pass, invitation or request";
    #[serde(default, skip_serializing_if = "none")] last: Option<u64> => Number, "attribute koval.last", "last seq in that file";
    #[serde(default, skip_serializing_if = "none")] last_digest: Option<String> => Digest, "attribute koval.last_digest", "digest of that last line";
    #[serde(default, skip_serializing_if = "none")] heads: Option<BTreeMap<String, Head>> => Heads, "attribute koval.heads", "last seq and digest of each class";
    #[serde(default, skip_serializing_if = "none")] address: Option<String> => Text, "attribute client.address (stable)", "network address, only in class address";
    #[serde(default, skip_serializing_if = "none")] nonce: Option<String> => Text, "attribute koval.nonce", "128 random bits beside an address";
    #[serde(default, skip_serializing_if = "none")] minute: Option<String> => Text, "attribute koval.minute", "the minute a number counts";
    #[serde(default)] text: String => Text, "attribute koval.text", "the core's own sentence, from fixed words";
    #[serde(default, skip_serializing_if = "none")] foreign: Option<BTreeMap<String, String>> => Words, "attributes koval.foreign.*", "words of strangers, cleaned";
    #[serde(default)] prev: String => Digest, "attribute koval.prev", "digest of the line before in the class";
}
