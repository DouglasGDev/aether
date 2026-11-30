//! O aperto de mão TLS do postgres, em Rust puro.
//!
//! O driver (`tokio-postgres`) traz o protocolo e a ficha, mas não traz TLS:
//! quem faz o canal cifrado é este módulo, que liga o `rustls` ao traço
//! `MakeTlsConnect` do driver. Sem isto, `SslMode::Prefer` — o padrão do driver
//! — caía em texto puro sem avisar, e `SslMode::Require` falhava sempre, porque
//! o único adaptador no build era o `NoTls`.
//!
//! A conferência do certificado é a da máquina do dono: as raízes saem do
//! repositório de certificados do Windows (`rustls-native-certs`), que é o que
//! o próprio Windows confia. Servidor com certificado auto-assinado em rede
//! local, portanto, só liga com a marca de TLS desligada no cadastro — e é
//! exatamente a escolha que o cadastro oferece.
//!
//! Nenhum cliente TLS nativo entra no meio: a mesma regra dos outros motores.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};

use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_postgres::tls::{ChannelBinding, MakeTlsConnect, TlsConnect, TlsStream};
use tokio_rustls::TlsConnector;

/// As raízes do Windows, lidas uma vez no processo. Uma leitura por conexão
/// custava uma varredura do repositório de certificados a cada ferramenta.
static RAIZES: OnceLock<Arc<ClientConfig>> = OnceLock::new();

/// A configuração do cliente, com o repositório do sistema. `rustls` é o
/// provedor de criptografia do processo, e nasce com o processo inteiro: dois
/// provedores instalados é um pânico na primeira conexão, não um aviso.
fn configuracao() -> Arc<ClientConfig> {
    RAIZES
        .get_or_init(|| {
            let _ = rustls::crypto::ring::default_provider().install_default();
            let mut raizes = RootCertStore::empty();
            for certificado in rustls_native_certs::load_native_certs().certs {
                // Um certificado ilegível no repositório do Windows não pode
                // derrubar a conexão inteira: o que não entra é o que não está
                // lá.
                let _ = raizes.add(certificado);
            }
            Arc::new(
                ClientConfig::builder()
                    .with_root_certificates(raizes)
                    .with_no_client_auth(),
            )
        })
        .clone()
}

/// O adaptador que o driver pede. `make_tls_connect` recebe o nome do servidor
/// — o IP ou o nome que o dono cadastrou —, e é ele que vai no SNI e na
/// conferência do certificado: o nome fica no próprio adaptador, porque o
/// traço `TlsConnect` não o carrega até `connect`.
#[derive(Clone)]
pub struct TlsDoSistema {
    pub servidor: String,
}

impl<S> MakeTlsConnect<S> for TlsDoSistema
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    type Stream = TokioStream<S>;
    type TlsConnect = TlsDoSistema;
    type Error = io::Error;

    fn make_tls_connect(&mut self, dominio: &str) -> Result<TlsDoSistema, io::Error> {
        Ok(TlsDoSistema { servidor: dominio.to_string() })
    }
}

impl<S> TlsConnect<S> for TlsDoSistema
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    type Stream = TokioStream<S>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = Result<TokioStream<S>, io::Error>> + Send>>;

    fn connect(self, fluxo: S) -> Self::Future {
        Box::pin(async move {
            let conector = TlsConnector::from(configuracao());
            // Um nome que não é nome de DNS válido — um IP, por exemplo — não
            // ganha exceção escondida: entra como está e a conferência falha se
            // o certificado não o cobrir, que é o que se quer.
            let servidor = rustls::pki_types::ServerName::try_from(self.servidor.clone())
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
            let fluxo = conector
                .connect(servidor, fluxo)
                .await
                .map_err(|e| {
                    // A causa real fica no encadeamento do rustls; o texto de
                    // cima («TLS handshake») não diz nada a quem vai consertar.
                    let mut detalhe = e.to_string();
                    let mut causa: Option<&(dyn std::error::Error + 'static)> =
                        std::error::Error::source(&e);
                    while let Some(origem) = causa {
                        detalhe.push_str(&format!(": {origem}"));
                        causa = std::error::Error::source(origem);
                    }
                    io::Error::other(detalhe)
                })?;
            Ok(TokioStream(fluxo))
        })
    }
}

/// O fluxo cifrado visto pelo driver: leitura, escrita e a informação de
/// `channel-binding` que o SCRAM do postgres pode pedir.
pub struct TokioStream<S>(tokio_rustls::client::TlsStream<S>);

impl<S> TlsStream for TokioStream<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    fn channel_binding(&self) -> ChannelBinding {
        match self.0.get_ref().1.peer_certificates() {
            Some(certificados) if !certificados.is_empty() => {
                ChannelBinding::tls_server_end_point(certificados[0].as_ref().to_vec())
            }
            _ => ChannelBinding::none(),
        }
    }
}

impl<S> AsyncRead for TokioStream<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl<S> AsyncWrite for TokioStream<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}
