//! Opt-in NBA metadata from host-reviewed ESPN-compatible HTTPS endpoints.

use std::fmt;

use iptv_core::sports::LeagueKey;
use iptv_import::CancelToken;
use iptv_providers::{SecretUrl, content_url};

use crate::network::{Client, NetFuture, Network};

use super::scoreboard::{self, Namespace, ProviderTeam};
use super::{FixtureBatch, FixtureError, FixtureProvider, FixtureWindow};

const MAX_ENDPOINT_BYTES: usize = 4096;

/// Two explicit endpoints approved by the host for schedule and directory use.
/// The application ships without an endpoint or automatic provider approval.
#[derive(Clone, PartialEq, Eq)]
pub struct EspnNbaEndpoints {
    scoreboard: SecretUrl,
    teams: SecretUrl,
}

impl fmt::Debug for EspnNbaEndpoints {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EspnNbaEndpoints")
            .finish_non_exhaustive()
    }
}

impl EspnNbaEndpoints {
    /// Accepts public HTTPS addresses with no credentials, query or fragment.
    /// The provider adds the bounded date query to the scoreboard endpoint.
    pub fn new(scoreboard: &str, teams: &str) -> Result<Self, FixtureError> {
        Ok(Self {
            scoreboard: reviewed_endpoint(scoreboard)?,
            teams: reviewed_endpoint(teams)?,
        })
    }
}

fn reviewed_endpoint(endpoint: &str) -> Result<SecretUrl, FixtureError> {
    let endpoint = endpoint.trim();
    if endpoint.len() > MAX_ENDPOINT_BYTES
        || !endpoint.starts_with("https://")
        || endpoint.contains(['?', '#'])
        || content_url::validate_uncredentialed_http(endpoint).is_err()
        || content_url::validate(endpoint).is_err()
    {
        return Err(FixtureError::Unsupported);
    }
    Ok(SecretUrl::new(endpoint))
}

/// Bounded, uncredentialed NBA fixture and team-directory client.
pub(super) struct EspnNbaProvider {
    endpoints: EspnNbaEndpoints,
    client: Client,
}

impl fmt::Debug for EspnNbaProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EspnNbaProvider")
            .finish_non_exhaustive()
    }
}

impl EspnNbaProvider {
    /// Prepares an isolated client. Network requests happen only on explicit reads.
    pub fn new(network: &dyn Network, endpoints: EspnNbaEndpoints) -> Result<Self, FixtureError> {
        Ok(Self {
            endpoints,
            client: scoreboard::client(network, Namespace::Espn)?,
        })
    }

    /// Reads the team directory after the host enables this source. The provider
    /// returns logo candidates, which still need separate artwork approval.
    pub fn teams(
        &self,
        cancel: CancelToken,
    ) -> NetFuture<'_, Result<Vec<ProviderTeam>, FixtureError>> {
        Box::pin(async move {
            let body = scoreboard::fetch_json(
                &self.client,
                self.endpoints.teams.expose(),
                cancel,
                Namespace::Espn,
            )
            .await?;
            scoreboard::parse_teams_for(&body, Namespace::Espn)
        })
    }
}

impl FixtureProvider for EspnNbaProvider {
    fn supports(&self, league: &LeagueKey) -> bool {
        scoreboard::supports(league)
    }

    fn fixtures(
        &self,
        window: FixtureWindow,
        cancel: CancelToken,
    ) -> NetFuture<'_, Result<FixtureBatch, FixtureError>> {
        Box::pin(async move {
            scoreboard::fixtures(
                &self.client,
                self.endpoints.scoreboard.expose(),
                &window,
                cancel,
                Namespace::Espn,
            )
            .await
        })
    }

    fn teams(&self, cancel: CancelToken) -> NetFuture<'_, Result<Vec<ProviderTeam>, FixtureError>> {
        EspnNbaProvider::teams(self, cancel)
    }
}
