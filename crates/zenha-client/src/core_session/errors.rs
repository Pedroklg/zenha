//! Interface text and classification of session errors.

use zenha_core::{CaptureEnd, SessionError};

pub(super) fn describe(error: &SessionError) -> String {
    match error {
        SessionError::InviteRejected => "Senha recusada pelo servidor.".to_owned(),
        SessionError::AccountAlreadyClaimed => {
            "Esta conta já está vinculada a outro PC. Use seu código de recuperação.".to_owned()
        }
        SessionError::AccountRequired => {
            "Este servidor exige uma conta vinculada. Use seu código de recuperação.".to_owned()
        }
        SessionError::DeviceSecretRejected => {
            "Este PC foi desvinculado da sua conta. Use seu código de recuperação.".to_owned()
        }
        SessionError::InvalidRecoveryCode => {
            "Código de recuperação inválido ou expirado.".to_owned()
        }
        SessionError::AccountRateLimited => {
            "Muitas tentativas de conta. Espere um pouco e tente novamente.".to_owned()
        }
        SessionError::AccountUnsupported => "Este servidor não suporta contas.".to_owned(),
        SessionError::RoomLocked(_) => "Esta sala tem senha.".to_owned(),
        SessionError::RoomPasswordRejected => "Senha da sala incorreta.".to_owned(),
        SessionError::RoomUnlockRateLimited => {
            "Muitas tentativas de senha. Espere um pouco e tente de novo.".to_owned()
        }
        SessionError::RoomInviteRejected => {
            "Salas do convite indisponíveis: o prazo acabou, a senha mudou ou o acesso foi retirado."
                .to_owned()
        }
        SessionError::RoomInviteUnsupported => {
            "Este servidor ainda não aceita salas no convite.".to_owned()
        }
        SessionError::TokenServer(reason) => describe_token_server(reason),
        SessionError::Connection(reason) => describe_connection(reason),
        SessionError::InvalidInput(detail) => describe_invalid_input(detail),
        SessionError::NotInRoom => {
            "Você precisa entrar em uma sala antes de fazer isso.".to_owned()
        }
        SessionError::ShareUnavailable => {
            "A transmissão de tela não está disponível nesta versão.".to_owned()
        }
        SessionError::ShareActive => "Já existe uma transmissão em andamento.".to_owned(),
        SessionError::TargetNotFound(_) => {
            "A tela ou janela escolhida não está mais disponível.".to_owned()
        }
        SessionError::CaptureEnded(reason) => match reason {
            CaptureEnd::TargetClosed => {
                "A transmissão terminou: a tela ou janela foi fechada ou ficou indisponível."
                    .to_owned()
            }
            CaptureEnd::RepeatedErrors => {
                "A transmissão terminou: a captura falhou várias vezes seguidas.".to_owned()
            }
            CaptureEnd::Failed(_) => {
                "A transmissão terminou porque ocorreu uma falha na captura de tela.".to_owned()
            }
        },
        SessionError::Video(_) => {
            "Não foi possível iniciar ou manter o vídeo da transmissão. Tente novamente.".to_owned()
        }
        SessionError::RateLimited => {
            "Muitas mensagens seguidas. Espere alguns segundos.".to_owned()
        }
        SessionError::Unauthorized => {
            "Não foi possível salvar: sessão expirada. Tente de novo.".to_owned()
        }
        SessionError::Chat(_) => {
            "O servidor não respondeu ao chat salvo. A mensagem não foi salva; tente de novo."
                .to_owned()
        }
        SessionError::Avatar(_) => {
            "Não foi possível atualizar a foto. Use PNG, JPEG ou WebP de até 2 MB e tente de novo."
                .to_owned()
        }
        SessionError::AdminInvalidPassword => "Senha de administrador incorreta.".to_owned(),
        SessionError::AdminUnauthorized => {
            "Sessão de administrador expirada. Entre novamente.".to_owned()
        }
        SessionError::AdminDisabled => {
            "O modo administrador não está habilitado neste servidor.".to_owned()
        }
        SessionError::AdminForbidden => "Sem permissão de administrador.".to_owned(),
        SessionError::AdminRateLimited => {
            "Muitas tentativas de login de administrador. Aguarde antes de tentar novamente."
                .to_owned()
        }
        SessionError::AdminTargetNotFound(_) => {
            "Sala, participante ou mensagem não encontrado no servidor.".to_owned()
        }
        SessionError::Admin(detail) => describe_admin(detail),
        SessionError::Internal(_) => {
            "Ocorreu um erro interno inesperado. Tente novamente.".to_owned()
        }
    }
}

fn describe_token_server(reason: &str) -> String {
    let lower = reason.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        "O servidor demorou para responder. Verifique sua conexão e tente novamente.".to_owned()
    } else if lower.contains("certificate")
        || lower.contains("tls")
        || lower.contains("ssl")
        || lower.contains("handshake")
    {
        "Não foi possível validar o certificado de segurança do servidor.".to_owned()
    } else if lower.contains("invalid url")
        || lower.contains("relative url")
        || lower.contains("builder error")
        || lower.contains("scheme")
    {
        "Endereço do servidor inválido. Verifique a URL informada.".to_owned()
    } else if lower.contains("dns")
        || lower.contains("failed to lookup")
        || lower.contains("connection refused")
        || lower.contains("error trying to connect")
        || lower.contains("error sending request")
        || lower.contains("offline")
        || lower.contains("connect")
        || lower.contains("network")
    {
        "Não foi possível conectar ao servidor. Verifique o endereço e sua conexão.".to_owned()
    } else if lower.contains("429") || lower.contains("too many requests") {
        "Muitas tentativas em sequência. Aguarde um instante e tente novamente.".to_owned()
    } else if lower.contains("500")
        || lower.contains("502")
        || lower.contains("503")
        || lower.contains("504")
    {
        "O servidor está temporariamente indisponível. Tente novamente em instantes.".to_owned()
    } else {
        "Não foi possível falar com o servidor. Verifique o endereço, a conexão e tente novamente."
            .to_owned()
    }
}

fn describe_connection(reason: &str) -> String {
    let lower = reason.to_ascii_lowercase();
    if lower.contains("token")
        || lower.contains("unauthorized")
        || lower.contains("401")
        || lower.contains("403")
        || lower.contains("expired")
    {
        "A autorização da chamada expirou ou foi recusada. Tente entrar novamente.".to_owned()
    } else {
        "Não foi possível conectar ao servidor de mídia. Verifique sua internet ou firewall e tente novamente."
            .to_owned()
    }
}

fn describe_invalid_input(detail: &str) -> String {
    let lower = detail.to_ascii_lowercase();
    if lower.contains("empty") {
        "Preencha o campo obrigatório e tente novamente.".to_owned()
    } else if lower.contains("too short") || lower.contains("at least") {
        "O texto informado é curto demais.".to_owned()
    } else if lower.contains("too long") || lower.contains("at most") {
        "O texto informado é longo demais.".to_owned()
    } else if lower.contains("invalid character") || lower.contains("control character") {
        "O texto contém caracteres inválidos.".to_owned()
    } else {
        "Dados inválidos. Verifique os valores informados e tente novamente.".to_owned()
    }
}

fn describe_admin(detail: &str) -> String {
    if detail == "cannot delete the last room" {
        return "Não é possível apagar a última sala.".to_owned();
    }
    let lower = detail.to_ascii_lowercase();
    let technical = lower.contains("error sending request")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("dns")
        || lower.contains("connect")
        || lower.contains("reqwest")
        || lower.contains("hyper")
        || lower.contains("status ")
        || lower.contains("500")
        || lower.contains("502")
        || lower.contains("503")
        || lower.contains("504");
    if technical {
        "Não foi possível concluir a ação de administrador por falha de comunicação com o servidor."
            .to_owned()
    } else {
        format!("Falha na ação de administrador: {detail}")
    }
}
