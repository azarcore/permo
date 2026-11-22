#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Site service: one site's in-memory state backed by its event log.
//!
//! A site is opened by verifying its hash chain and replaying every event.
//! A command is executed on a clone of the state, its event appended
//! atomically after the state's head, and only then does the clone replace
//! the state — the in-memory state is never ahead of the database. A stale
//! service (another writer appended first) reloads and reports `Conflict`.

use std::sync::Arc;

use permo_core::{ActorId, Clock, SiteId};
use permo_events::{
    Command, CommandEnvelope, CommandRejected, EventBody, MemoryResolver, PackPin, ReplayError,
    SiteState, decode, replay, truncate_micros,
};
use permo_store::{ChainError, NewEvent, Store, StoreError};

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Chain(#[from] ChainError),
    #[error(transparent)]
    Replay(#[from] ReplayError),
    #[error("command rejected: {0}")]
    Rejected(#[from] CommandRejected),
    /// Another writer appended first; the service has reloaded the site and
    /// the command was not executed. The caller decides whether to retry.
    #[error("the site changed concurrently; reloaded, command not executed")]
    Conflict,
}

/// One open site.
pub struct SiteService {
    store: Store,
    clock: Arc<dyn Clock>,
    site: SiteId,
    state: SiteState,
    /// Every pack pinned by the site's events so far.
    resolver: MemoryResolver,
}

impl SiteService {
    /// Creates `site`. The `SiteCreated` body is checked with
    /// `SiteState::create` before anything is written.
    pub async fn create(
        store: Store,
        clock: Arc<dyn Clock>,
        site: SiteId,
        site_model_toml: String,
        vocabulary_toml: String,
        packs: Vec<PackPin>,
        admins: Vec<ActorId>,
    ) -> Result<SiteService, ServiceError> {
        let body = EventBody::SiteCreated {
            site: site.as_str().to_string(),
            site_model_toml,
            vocabulary_toml,
            packs,
            admins: admins.iter().map(|a| a.as_str().to_string()).collect(),
        };
        let resolver = store.resolver_for(std::slice::from_ref(&body)).await?;
        let state = SiteState::create(&body, &resolver)?;
        store
            .create_site(
                &site,
                NewEvent {
                    body,
                    recorded_at: truncate_micros(clock.now()),
                },
            )
            .await?;
        Ok(SiteService {
            store,
            clock,
            site,
            state,
            resolver,
        })
    }

    /// Opens `site`: verifies its hash chain, decodes every payload and
    /// replays the events (which re-checks every recorded outcome).
    pub async fn open(
        store: Store,
        clock: Arc<dyn Clock>,
        site: SiteId,
    ) -> Result<SiteService, ServiceError> {
        let report = store.verify_chain(&site).await?;
        // Events appended after verification are ignored: only the verified
        // prefix is replayed (the log is append-only).
        let events: Vec<_> = store
            .read_events(&site)
            .await?
            .into_iter()
            .take(report.events)
            .collect();
        if events.last().map(|e| (e.seq, e.hash.as_str()))
            != Some((report.head_seq, report.head_hash.as_str()))
        {
            return Err(ChainError::HeadMismatch {
                head_seq: report.head_seq,
                last_seq: events.last().map_or(0, |e| e.seq),
            }
            .into());
        }
        let bodies = events
            .iter()
            .map(|e| decode(&e.payload).map_err(ReplayError::from))
            .collect::<Result<Vec<_>, _>>()?;
        let resolver = store.resolver_for(&bodies).await?;
        let state = replay(&bodies, &resolver)?;
        Ok(SiteService {
            store,
            clock,
            site,
            state,
            resolver,
        })
    }

    /// Executes `env` and appends its event. Rejected commands write
    /// nothing. On a sequence conflict the site is reloaded and `Conflict`
    /// returned; on any error the state is unchanged (or reloaded).
    pub async fn execute(&mut self, env: CommandEnvelope) -> Result<EventBody, ServiceError> {
        let mut resolver = self.resolver.clone();
        if let Command::ActivatePacks { packs } = &env.command {
            for pin in packs {
                if resolver.0.contains_key(pin) {
                    continue;
                }
                match self.store.pack_sources(pin).await {
                    Ok(sources) => {
                        resolver.0.insert(pin.clone(), sources);
                    }
                    // Not published: `execute` rejects it with
                    // `PackUnavailable`, without an event. A hash mismatch
                    // (stored files altered) is a tamper signal and is
                    // reported as a store error, never as "not found".
                    Err(StoreError::PackNotFound { .. }) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        let mut next = self.state.clone();
        let body = next.execute(env, &resolver)?;
        let event = NewEvent {
            body: body.clone(),
            recorded_at: truncate_micros(self.clock.now()),
        };
        match self
            .store
            .append(&self.site, self.state.seq, std::slice::from_ref(&event))
            .await
        {
            Ok(_) => {
                self.state = next;
                self.resolver = resolver;
                Ok(body)
            }
            Err(StoreError::SeqConflict { .. }) => {
                *self = SiteService::open(
                    self.store.clone(),
                    Arc::clone(&self.clock),
                    self.site.clone(),
                )
                .await?;
                Err(ServiceError::Conflict)
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn state(&self) -> &SiteState {
        &self.state
    }

    pub fn site(&self) -> &SiteId {
        &self.site
    }
}
