//! The part of reqwest that Mist uses. A page may only fetch what the other
//! site allows, so every request is refused for now.
pub(crate) use axum::http::{Method, StatusCode};
use std::time::Duration;
pub(crate) use url::Url;

pub(crate) mod header {
    pub(crate) use axum::http::header::{HeaderMap, HeaderName, HeaderValue};
}

pub(crate) mod redirect {
    pub(crate) struct Policy;
    impl Policy {
        pub(crate) fn none() -> Self {
            Self
        }
    }
}

#[derive(Debug)]
pub(crate) struct Error;

impl Error {
    pub(crate) fn without_url(self) -> Self {
        self
    }
    pub(crate) fn is_timeout(&self) -> bool {
        false
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("downloads are not available in the browser version yet")
    }
}

impl std::error::Error for Error {}

#[derive(Clone)]
pub(crate) struct Client;

pub(crate) struct ClientBuilder;

impl ClientBuilder {
    pub(crate) fn redirect(self, _: redirect::Policy) -> Self {
        self
    }
    pub(crate) fn connect_timeout(self, _: Duration) -> Self {
        self
    }
    pub(crate) fn timeout(self, _: Duration) -> Self {
        self
    }
    pub(crate) fn user_agent(self, _: &str) -> Self {
        self
    }
    pub(crate) fn https_only(self, _: bool) -> Self {
        self
    }
    pub(crate) fn build(self) -> Result<Client, Error> {
        Ok(Client)
    }
}

impl Client {
    pub(crate) fn builder() -> ClientBuilder {
        ClientBuilder
    }
    pub(crate) fn request<U>(&self, _: Method, _: U) -> RequestBuilder {
        RequestBuilder
    }
    pub(crate) fn get<U>(&self, _: U) -> RequestBuilder {
        RequestBuilder
    }
}

pub(crate) struct RequestBuilder;

impl RequestBuilder {
    pub(crate) fn headers(self, _: header::HeaderMap) -> Self {
        self
    }
    pub(crate) fn body<B>(self, _: B) -> Self {
        self
    }
    pub(crate) async fn send(self) -> Result<Response, Error> {
        Err(Error)
    }
}

/// Never made while requests are refused.
pub(crate) enum Response {}

impl Response {
    pub(crate) fn status(&self) -> StatusCode {
        match *self {}
    }
    pub(crate) fn headers(&self) -> &header::HeaderMap {
        match *self {}
    }
    pub(crate) fn headers_mut(&mut self) -> &mut header::HeaderMap {
        match *self {}
    }
    pub(crate) fn content_length(&self) -> Option<u64> {
        match *self {}
    }
    pub(crate) async fn chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
        match *self {}
    }
}
