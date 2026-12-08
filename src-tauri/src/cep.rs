use rand::{rngs::OsRng, seq::SliceRandom};
use serde::Deserialize;
use std::time::{Duration, Instant};
use tanuki_command::CEP_STATES;

use crate::remote::{self, Provider};

#[derive(Deserialize)]
struct Address {
    cep: String,
    logradouro: String,
    bairro: String,
    localidade: String,
    uf: String,
    #[serde(default)]
    complemento: String,
    #[serde(default)]
    estado: String,
}

pub async fn find(
    state: Option<&'static str>,
    prefix: Option<String>,
) -> Result<(String, String), String> {
    remote::lookup(move || {
        let (uf, capital) = state
            .and_then(|requested| CEP_STATES.iter().find(|(uf, _)| *uf == requested))
            .unwrap_or_else(|| CEP_STATES.choose(&mut OsRng).expect("state list is fixed"));
        let records: Vec<Address> = remote::get_json(
            Provider::ViaCep { uf, capital },
            &[],
            Instant::now() + Duration::from_secs(5),
        )?;
        let records: Vec<_> = records.into_iter().filter_map(|record| {
            let digits = record.cep.replace('-', "");
            (record.uf == *uf
                && digits.len() == 8
                && digits.bytes().all(|byte| byte.is_ascii_digit())
                && !record.logradouro.trim().is_empty()
                && !record.bairro.trim().is_empty()
                && !record.localidade.trim().is_empty()
                && prefix.as_ref().is_none_or(|prefix| digits.starts_with(prefix)))
                .then_some((digits, record))
        }).collect();
        let (digits, record) = records.choose(&mut OsRng)
            .ok_or_else(|| format!("ViaCEP returned no matching street addresses for {uf}. Try another state or omit the prefix."))?;
        let clean = |value: &str| remote::plain_text(value).chars().take(100).collect::<String>();
        let street = clean(&record.logradouro);
        let neighborhood = clean(&record.bairro);
        let city = clean(&record.localidade);
        let full_state = clean(&record.estado);
        let region = if full_state.is_empty() { uf.to_string() } else { format!("{full_state} ({uf})") };
        let detail = clean(&record.complemento);
        let street = if detail.is_empty() { street } else { format!("{street} · {detail}") };
        Ok((digits.clone(), format!("{street}\nBairro: {neighborhood}\n{city}, {region}")))
    }).await
}
