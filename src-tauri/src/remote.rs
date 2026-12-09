use serde::de::DeserializeOwned;
use std::time::{Duration, Instant};
use tanuki_command::{CustomCommand, run_custom};
use tokio::sync::Semaphore;

// A lookup holds its slot across all of its requests, including Wikipedia section lookups.
static LOOKUP_SLOTS: Semaphore = Semaphore::const_new(2);

#[derive(Clone, Copy)]
pub enum Provider {
    Wikipedia,
    Jisho,
    JokeApi,
    ViaCep {
        uf: &'static str,
        capital: &'static str,
    },
}

impl Provider {
    fn url(self) -> String {
        match self {
            Self::Wikipedia => "https://en.wikipedia.org/w/api.php".into(),
            Self::Jisho => "https://jisho.org/api/v1/search/words".into(),
            Self::JokeApi => {
                "https://v2.jokeapi.dev/joke/Programming,Pun?safe-mode&lang=en&amount=8&blacklistFlags=nsfw,religious,political,racist,sexist,explicit".into()
            }
            Self::ViaCep { uf, capital } => format!("https://viacep.com.br/ws/{uf}/{capital}/Rua/json/"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Wikipedia => "Wikipedia",
            Self::Jisho => "Jisho",
            Self::JokeApi => "JokeAPI",
            Self::ViaCep { .. } => "ViaCEP",
        }
    }
}

pub async fn lookup<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let permit = LOOKUP_SLOTS
        .try_acquire()
        .map_err(|_| "Tanuki is busy with other lookups. Try again in a moment.")?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|_| "The lookup stopped unexpectedly.".to_owned())?
}

pub fn get_json<T: DeserializeOwned>(
    provider: Provider,
    params: &[&str],
    deadline: Instant,
) -> Result<T, String> {
    let timeout = deadline
        .saturating_duration_since(Instant::now())
        .min(Duration::from_secs(5));
    if timeout < Duration::from_millis(200) {
        return Err("Lookup timed out.".into());
    }
    let seconds = format!("{:.3}", timeout.as_secs_f64());
    // Keep the URL separate from encoded parameter values. Ignore curl's local config
    // so it cannot silently change the transport, certificate checks, or destination.
    let url = provider.url();
    let mut args: Vec<_> = [
        "-q",
        "--silent",
        "--show-error",
        "--globoff",
        "--get",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-redirs",
        "0",
        "--tlsv1.2",
        "--connect-timeout",
        "3",
        "--max-time",
        &seconds,
        "--max-filesize",
        "65000",
        "--header",
        "Accept: application/json",
        "--write-out",
        "\n%{http_code}\n%{content_type}",
        "--user-agent",
        concat!(
            "Tanuki/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/gustawalk/tanuki; desktop pet)"
        ),
        "--url",
        &url,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    for param in params {
        let (key, value) = param.split_once('=').ok_or("Invalid lookup parameter.")?;
        if key.is_empty()
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
            || value.len() > 1024
            || value.chars().any(char::is_control)
        {
            return Err("Invalid lookup parameter.".into());
        }
        args.extend(["--data-urlencode".into(), (*param).into()]);
    }
    let request = CustomCommand {
        name: "content-lookup".into(),
        executable: "curl".into(),
        args,
        timeout_ms: timeout.as_millis() as u64 + 300,
        auto_copy: false,
    };
    let content = run_custom(&request, &[]).map_err(|error| {
        format!(
            "Could not complete the secure {} lookup: {error}",
            provider.name()
        )
    })?;
    parse_response(&content)
}

fn parse_response<T: DeserializeOwned>(response: &str) -> Result<T, String> {
    let (body_and_status, content_type) = response
        .rsplit_once('\n')
        .ok_or("Missing response format.")?;
    let (body, status) = body_and_status
        .rsplit_once('\n')
        .ok_or("Missing response status.")?;
    if status
        .parse::<u16>()
        .ok()
        .filter(|status| (200..300).contains(status))
        .is_none()
    {
        return Err(format!("The service returned HTTP {status}."));
    }
    let media_type = content_type.split(';').next().unwrap_or_default().trim();
    if !media_type.eq_ignore_ascii_case("application/json") {
        return Err("The service did not return JSON.".into());
    }
    serde_json::from_str(body).map_err(|_| "The service returned an unreadable response.".into())
}

pub fn plain_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
        .chars().filter(|c| !c.is_control() &&
            !matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_successful_json_responses() {
        assert!(
            parse_response::<serde_json::Value>(
                "{\"ok\":true}\n200\napplication/json; charset=utf-8"
            )
            .is_ok()
        );
        assert!(
            parse_response::<serde_json::Value>("{\"ok\":true}\n302\napplication/json").is_err()
        );
        assert!(parse_response::<serde_json::Value>("{\"ok\":true}\n200\ntext/html").is_err());
        assert!(parse_response::<serde_json::Value>("<html>\n200\napplication/json").is_err());
    }

    #[test]
    fn display_text_drops_controls_and_direction_overrides() {
        assert_eq!(plain_text("A\u{202e} B\0\nC"), "A B C");
    }
}
