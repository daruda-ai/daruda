//! Strict SKILL.md import; ordinary Markdown remains an exact instruction body.
use super::frontmatter::{SkillFrontmatter, parse_frontmatter, split_frontmatter};

#[derive(Clone, Debug)]
pub struct ImportedSkill {
    pub source: String,
    pub frontmatter: SkillFrontmatter,
    pub body: String,
}

/// A source that opens frontmatter it never closes, whose frontmatter is not
/// a mapping, or whose known keys carry the wrong YAML type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a valid SKILL.md")]
pub struct InvalidSkill;

/// Parse a pasted or copied SKILL.md, keeping its exact source and body.
pub fn parse(source: &str) -> Result<ImportedSkill, InvalidSkill> {
    let (yaml, body) = split_frontmatter(source);
    if yaml.is_none()
        && source
            .trim_start_matches('\u{feff}')
            .lines()
            .next()
            .is_some_and(|l| l.trim() == "---")
    {
        return Err(InvalidSkill);
    }
    let frontmatter = if let Some(yaml) = yaml {
        let value: yaml_serde::Value = yaml_serde::from_str(yaml).map_err(|_| InvalidSkill)?;
        if !matches!(
            value,
            yaml_serde::Value::Mapping(_) | yaml_serde::Value::Null
        ) {
            return Err(InvalidSkill);
        }
        if let yaml_serde::Value::Mapping(map) = &value {
            for (key, value) in map {
                let key = key.as_str().ok_or(InvalidSkill)?;
                let valid = match key {
                    "name" | "description" | "argument-hint" | "when_to_use" | "model"
                    | "context" | "agent" | "effort" | "shell" => value.is_string(),
                    "disable-model-invocation" | "user-invocable" => value.is_bool(),
                    "allowed-tools" | "paths" | "arguments" => {
                        value.is_string()
                            || value
                                .as_sequence()
                                .is_some_and(|s| s.iter().all(yaml_serde::Value::is_string))
                    }
                    _ => true,
                };
                if !valid {
                    return Err(InvalidSkill);
                }
            }
        }
        parse_frontmatter(yaml).map_err(|_| InvalidSkill)?
    } else {
        SkillFrontmatter::empty()
    };
    Ok(ImportedSkill {
        source: source.into(),
        frontmatter,
        body: body.into(),
    })
}
