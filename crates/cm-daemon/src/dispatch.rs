//! Routes decoded requests to their handlers. The `reply::<M>` wrapper ties each handler's
//! result type to the method's declared output.

use std::sync::Arc;

use cm_proto::method::{self, Call, DecodeError, Method};
use cm_proto::{ApiError, ClientKind, Request, Response};
use serde_json::Value;

use crate::chat::handlers::{self as chat, ChatConnection};
use crate::chat_host::handlers as chat_host;
use crate::connection::ConnectionId;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::handlers::{
    auth, browser, components, folders, hardware, instances, instructions, login, mcp, preferences,
    proxies, system, update,
};
use crate::lead::handlers as lead;
use crate::remote::handlers as remote;
use crate::teams::checks as teams_checks;
use crate::teams::dispatch as teams_dispatch;
use crate::teams::handlers as teams;
use crate::teams::integration as teams_integration;
use crate::teams::matrix as teams_matrix;
use crate::teams::outcomes as teams_outcomes;
use crate::teams::profiles as teams_profiles;
use crate::{account_archive, backup, feedback, shortcuts, ssh_access, team, wallpaper};

/// Answers `request` from a client whose hello said it is `client`, at `client_version`,
/// on the connection `connection` whose part in the chat is `chat`.
pub(crate) async fn dispatch(
    daemon: &Arc<Daemon>,
    request: Request,
    client: ClientKind,
    connection: ConnectionId,
    client_version: &str,
    chat: &ChatConnection,
) -> Response {
    let outcome = match chat::check_shape(&request.method, &request.params) {
        Err(error) => Err(error),
        Ok(()) => match Call::decode(&request.method, request.params) {
            Ok(call) => {
                let caller = remote::Caller { client, connection };
                run(daemon, call, caller, client_version, chat).await
            }
            Err(error) => Err(decode_error(error)),
        },
    };
    if let Err(error) = &outcome {
        tracing::debug!(method = %request.method, code = %error.code, "request failed");
    }
    Response::new(request.id, outcome)
}

async fn run(
    daemon: &Arc<Daemon>,
    call: Call,
    caller: remote::Caller,
    client_version: &str,
    connection: &ChatConnection,
) -> Result<Value, ApiError> {
    let client = caller.client;
    match call {
        Call::SystemStatus(()) => reply::<method::SystemStatus>(Ok(system::status(daemon))),
        Call::SystemSnapshot(()) => reply::<method::SystemSnapshot>(system::snapshot(daemon).await),
        Call::SystemShutdown(params) => {
            reply::<method::SystemShutdown>(system::check_shutdown(daemon, &params))
        }
        Call::SystemDoctor(()) => reply::<method::SystemDoctor>(system::doctor(daemon).await),
        Call::SystemDiskUsage(()) => {
            reply::<method::SystemDiskUsage>(system::disk_usage(daemon).await)
        }
        Call::FeedbackPrepare(params) => {
            reply::<method::FeedbackPrepare>(feedback::prepare(daemon, params).await)
        }
        Call::FeedbackAddImage(params) => {
            reply::<method::FeedbackAddImage>(feedback::add_image(daemon, params).await)
        }
        Call::FeedbackRemoveImage(params) => {
            reply::<method::FeedbackRemoveImage>(feedback::remove_image(daemon, params).await)
        }
        Call::FeedbackSubmit(params) => {
            reply::<method::FeedbackSubmit>(feedback::submit(daemon, params).await)
        }
        Call::FeedbackDiscard(params) => {
            reply::<method::FeedbackDiscard>(feedback::discard(daemon, params).await)
        }
        Call::FeedbackClaudeList(()) => {
            reply::<method::FeedbackClaudeList>(daemon.claude_reports.list().await)
        }
        Call::FeedbackClaudeGet(params) => {
            reply::<method::FeedbackClaudeGet>(daemon.claude_reports.get(params).await)
        }
        Call::SharePageList(()) => reply::<method::SharePageList>(daemon.share_pages.list().await),
        Call::SharePageSetEnabled(params) => {
            reply::<method::SharePageSetEnabled>(daemon.share_pages.set_enabled(params).await)
        }
        Call::SharePageSetExpiry(params) => {
            reply::<method::SharePageSetExpiry>(daemon.share_pages.set_expiry(params).await)
        }
        Call::SharePageDelete(params) => {
            reply::<method::SharePageDelete>(daemon.share_pages.delete(params).await)
        }
        Call::SystemReset(params) => {
            let reset = system::reset(daemon, params).await;
            if reset.is_ok() {
                daemon.remote.void(crate::remote::VoidReason::Reset).await;
            }
            reply::<method::SystemReset>(reset)
        }
        Call::EventsSubscribe(_) => Err(ApiError::invalid_request(
            "events.subscribe is handled by the connection",
        )),
        Call::InstanceList(()) => reply::<method::InstanceList>(instances::list(daemon).await),
        Call::InstanceGet(params) => {
            reply::<method::InstanceGet>(instances::get(daemon, params).await)
        }
        Call::InstanceCreate(params) => {
            reply::<method::InstanceCreate>(instances::create(daemon, params).await)
        }
        Call::InstanceUpdate(params) => {
            reply::<method::InstanceUpdate>(instances::update(daemon, params).await)
        }
        Call::InstanceDelete(params) => {
            reply::<method::InstanceDelete>(instances::delete(daemon, params).await)
        }
        Call::InstanceSetAvatar(params) => {
            reply::<method::InstanceSetAvatar>(crate::avatar::set(daemon, params).await)
        }
        Call::InstanceClearAvatar(params) => {
            reply::<method::InstanceClearAvatar>(crate::avatar::clear(daemon, params).await)
        }
        Call::InstanceAvatarGet(params) => {
            reply::<method::InstanceAvatarGet>(crate::avatar::get(daemon, params).await)
        }
        Call::InstanceStart(params) => {
            reply::<method::InstanceStart>(instances::start(daemon, params).await)
        }
        Call::InstanceStop(params) => {
            reply::<method::InstanceStop>(instances::stop(daemon, params).await)
        }
        Call::InstanceRestart(params) => {
            reply::<method::InstanceRestart>(instances::restart(daemon, params).await)
        }
        Call::InstanceStopAll(params) => {
            reply::<method::InstanceStopAll>(instances::stop_all(daemon, params).await)
        }
        Call::InstanceSessions(params) => {
            reply::<method::InstanceSessions>(instances::sessions(daemon, params).await)
        }
        Call::InstanceUsageGet(params) => {
            reply::<method::InstanceUsageGet>(crate::meters::get(daemon, params).await)
        }
        Call::InstructionsGet(params) => {
            reply::<method::InstructionsGet>(instructions::get(daemon, params).await)
        }
        Call::InstructionsSet(params) => {
            reply::<method::InstructionsSet>(instructions::set(daemon, params).await)
        }
        Call::HardwarePresets(()) => reply::<method::HardwarePresets>(hardware::presets()),
        Call::ClaudeLaunchOptions(()) => {
            reply::<method::ClaudeLaunchOptions>(Ok(crate::claude_launch::catalog()))
        }
        Call::BrowserOpen(params) => {
            reply::<method::BrowserOpen>(browser::open(daemon, params).await)
        }
        Call::BrowserClose(params) => {
            reply::<method::BrowserClose>(browser::close(daemon, params).await)
        }
        Call::BrowserStatusGet(params) => {
            reply::<method::BrowserStatusGet>(browser::status(daemon, params).await)
        }
        Call::BrowserClaudeExtension(params) => {
            reply::<method::BrowserClaudeExtension>(browser::claude_extension(daemon, params).await)
        }
        Call::BrowserLocalServicesList(params) => reply::<method::BrowserLocalServicesList>(
            crate::browser::local_services::handlers::list(daemon, params).await,
        ),
        Call::BrowserLocalServiceSet(params) => reply::<method::BrowserLocalServiceSet>(
            crate::browser::local_services::handlers::set(daemon, params).await,
        ),
        Call::BrowserLocalServiceRemove(params) => reply::<method::BrowserLocalServiceRemove>(
            crate::browser::local_services::handlers::remove(daemon, params).await,
        ),
        Call::ProxyList(()) => reply::<method::ProxyList>(proxies::list(daemon).await),
        Call::ProxyCreate(params) => {
            reply::<method::ProxyCreate>(proxies::create(daemon, params).await)
        }
        Call::ProxyUpdate(params) => {
            reply::<method::ProxyUpdate>(proxies::update(daemon, params).await)
        }
        Call::ProxyDelete(params) => {
            reply::<method::ProxyDelete>(proxies::delete(daemon, params).await)
        }
        Call::ProxyTest(params) => reply::<method::ProxyTest>(proxies::test(daemon, params).await),
        Call::ProxyTestDraft(params) => {
            reply::<method::ProxyTestDraft>(proxies::test_draft(daemon, params).await)
        }
        Call::ProxyParseLink(params) => {
            reply::<method::ProxyParseLink>(proxies::parse_link(params))
        }
        Call::FolderList(()) => reply::<method::FolderList>(folders::list(daemon).await),
        Call::FolderAdd(params) => reply::<method::FolderAdd>(folders::add(daemon, params).await),
        Call::FolderSetAccess(params) => {
            reply::<method::FolderSetAccess>(folders::set_access(daemon, params).await)
        }
        Call::FolderSetReadOnly(params) => {
            reply::<method::FolderSetReadOnly>(folders::set_read_only(daemon, params).await)
        }
        Call::FolderRemove(params) => {
            reply::<method::FolderRemove>(folders::remove(daemon, params).await)
        }
        Call::FolderRefresh(params) => {
            reply::<method::FolderRefresh>(folders::refresh(daemon, params).await)
        }
        Call::FolderCheck(params) => {
            reply::<method::FolderCheck>(folders::check(daemon, params).await)
        }
        Call::FolderWorkspace(params) => {
            reply::<method::FolderWorkspace>(folders::workspace(daemon, params).await)
        }
        Call::PrefsGet(()) => reply::<method::PrefsGet>(Ok(preferences::get(daemon))),
        Call::PrefsUpdate(params) => {
            reply::<method::PrefsUpdate>(preferences::update(daemon, params).await)
        }
        Call::WallpaperBeginUpload(params) => {
            reply::<method::WallpaperBeginUpload>(wallpaper::begin_upload(daemon, params))
        }
        Call::WallpaperUploadChunk(params) => {
            reply::<method::WallpaperUploadChunk>(wallpaper::upload_chunk(daemon, params).await)
        }
        Call::WallpaperSet(params) => {
            reply::<method::WallpaperSet>(wallpaper::set(daemon, params).await)
        }
        Call::WallpaperClear(()) => reply::<method::WallpaperClear>(wallpaper::clear(daemon).await),
        Call::WallpaperGet(params) => {
            reply::<method::WallpaperGet>(wallpaper::get(daemon, params).await)
        }
        Call::ShortcutsStatus(()) => {
            reply::<method::ShortcutsStatus>(shortcuts::status(daemon).await)
        }
        Call::ShortcutsInstall(params) => {
            reply::<method::ShortcutsInstall>(shortcuts::install(daemon, params).await)
        }
        Call::ShortcutsUninstall(()) => {
            reply::<method::ShortcutsUninstall>(shortcuts::uninstall(daemon).await)
        }
        Call::AccountArchiveCreate(params) => reply::<method::AccountArchiveCreate>(
            account_archive::create(Arc::clone(daemon), params).await,
        ),
        Call::AccountArchiveInspect(params) => {
            reply::<method::AccountArchiveInspect>(account_archive::inspect(daemon, params).await)
        }
        Call::AccountArchiveImport(params) => reply::<method::AccountArchiveImport>(
            account_archive::import(Arc::clone(daemon), params).await,
        ),
        Call::AccountArchiveCancel(params) => {
            reply::<method::AccountArchiveCancel>(account_archive::cancel(&params))
        }
        Call::BackupCreate(params) => {
            reply::<method::BackupCreate>(backup::create(daemon, params).await)
        }
        Call::BackupInspect(params) => {
            reply::<method::BackupInspect>(backup::inspect(params).await)
        }
        Call::BackupRestore(params) => {
            reply::<method::BackupRestore>(backup::restore(daemon, params).await)
        }
        Call::ComponentsList(()) => reply::<method::ComponentsList>(components::list(daemon).await),
        Call::ComponentsInstall(params) => {
            reply::<method::ComponentsInstall>(components::install(daemon, params).await)
        }
        Call::ComponentsCancel(params) => {
            reply::<method::ComponentsCancel>(components::cancel(daemon, params).await)
        }
        Call::ComponentsRemove(params) => {
            reply::<method::ComponentsRemove>(components::remove(daemon, params).await)
        }
        Call::AuthStatusGet(()) => reply::<method::AuthStatusGet>(auth::status(daemon).await),
        Call::AuthSignInOptions(()) => {
            reply::<method::AuthSignInOptions>(auth::sign_in_options(daemon).await)
        }
        Call::AuthSendCode(params) => {
            reply::<method::AuthSendCode>(auth::send_code(daemon, params).await)
        }
        Call::AuthRegister(params) => {
            reply::<method::AuthRegister>(auth::register(daemon, params).await)
        }
        Call::AuthLogin(params) => reply::<method::AuthLogin>(auth::login(daemon, params).await),
        Call::AuthLogout(()) => {
            // The phones hear it from this computer before the server closes the relay.
            daemon.remote.before_sign_out().await;
            reply::<method::AuthLogout>(auth::logout(daemon).await)
        }
        Call::AuthStartWebSignIn(params) => {
            reply::<method::AuthStartWebSignIn>(auth::start_web_sign_in(daemon, params).await)
        }
        Call::AuthCancelWebSignIn(()) => {
            reply::<method::AuthCancelWebSignIn>(auth::cancel_web_sign_in(daemon))
        }
        Call::AuthPasskeys(()) => reply::<method::AuthPasskeys>(auth::passkeys(daemon).await),
        Call::AuthRemovePasskey(params) => {
            reply::<method::AuthRemovePasskey>(auth::remove_passkey(daemon, params).await)
        }
        Call::AuthAddPasskey(()) => {
            reply::<method::AuthAddPasskey>(auth::add_passkey(daemon).await)
        }
        Call::AuthIdentities(()) => reply::<method::AuthIdentities>(auth::identities(daemon).await),
        Call::ProfileUpdate(params) => {
            reply::<method::ProfileUpdate>(auth::update_profile(daemon, params).await)
        }
        Call::ProfileSetAvatar(params) => {
            reply::<method::ProfileSetAvatar>(auth::set_avatar(daemon, params).await)
        }
        Call::ProfileRemoveAvatar(()) => {
            reply::<method::ProfileRemoveAvatar>(auth::remove_avatar(daemon).await)
        }
        Call::UpdateStatusGet(()) => reply::<method::UpdateStatusGet>(Ok(update::status(daemon))),
        Call::UpdateCheck(()) => reply::<method::UpdateCheck>(Ok(update::check(daemon).await)),
        Call::UpdateDownload(()) => reply::<method::UpdateDownload>(update::download(daemon)),
        Call::UpdateFileGet(()) => reply::<method::UpdateFileGet>(update::file(daemon).await),
        Call::LoginDismiss(params) => reply::<method::LoginDismiss>(login::dismiss(daemon, params)),
        Call::GuardList(()) => reply::<method::GuardList>(crate::guard::list(daemon).await),
        Call::GuardRestore(params) => {
            reply::<method::GuardRestore>(crate::guard::restore(daemon, params).await)
        }
        Call::PortList(()) => reply::<method::PortList>(crate::port_forward::list(daemon).await),
        Call::PortInterfaces(()) => {
            reply::<method::PortInterfaces>(crate::port_forward::interfaces().await)
        }
        Call::PortAdd(params) => {
            reply::<method::PortAdd>(crate::port_forward::add(daemon, params).await)
        }
        Call::PortUpdate(params) => {
            reply::<method::PortUpdate>(crate::port_forward::update(daemon, params).await)
        }
        Call::PortRemove(params) => {
            reply::<method::PortRemove>(crate::port_forward::remove(daemon, params).await)
        }
        Call::SshList(()) => reply::<method::SshList>(ssh_access::list(daemon).await),
        Call::SshEnable(params) => {
            reply::<method::SshEnable>(ssh_access::enable(daemon, params).await)
        }
        Call::SshDisable(params) => {
            reply::<method::SshDisable>(ssh_access::disable(daemon, params).await)
        }
        Call::SshTest(params) => reply::<method::SshTest>(ssh_access::test(daemon, params).await),
        Call::McpList(()) => reply::<method::McpList>(mcp::list(daemon).await),
        Call::McpSetEnabled(params) => {
            reply::<method::McpSetEnabled>(mcp::set_enabled(daemon, params).await)
        }
        Call::McpAdd(params) => reply::<method::McpAdd>(mcp::add(daemon, params).await),
        Call::McpRemove(params) => reply::<method::McpRemove>(mcp::remove(daemon, params).await),
        Call::HostStatus(()) => reply::<method::HostStatus>(mcp::host_status(daemon).await),
        Call::ConversationsInUse(params) => {
            reply::<method::ConversationsInUse>(crate::conversations::in_use(daemon, params).await)
        }
        Call::ConversationsOrigins(params) => reply::<method::ConversationsOrigins>(
            crate::conversations::origins(daemon, params).await,
        ),
        Call::ConversationsStatus(()) => {
            reply::<method::ConversationsStatus>(crate::conversations::status(daemon).await)
        }
        Call::ConversationsLabels(params) => {
            reply::<method::ConversationsLabels>(crate::conversations::labels(daemon, params).await)
        }
        Call::ConversationsRename(params) => {
            reply::<method::ConversationsRename>(crate::conversations::rename(daemon, params).await)
        }
        Call::ConversationsPin(params) => {
            reply::<method::ConversationsPin>(crate::conversations::pin(daemon, params).await)
        }
        Call::ConversationsDelete(params) => {
            reply::<method::ConversationsDelete>(crate::conversations::delete(daemon, params).await)
        }
        Call::ConversationsIndex(params) => {
            reply::<method::ConversationsIndex>(crate::conversations::index(daemon, params).await)
        }
        Call::ConversationsArrangeProjects(params) => {
            reply::<method::ConversationsArrangeProjects>(
                crate::conversations::arrange_projects(daemon, params).await,
            )
        }
        Call::ConversationsLink(params) => {
            reply::<method::ConversationsLink>(crate::conversations::link(daemon, params).await)
        }
        Call::TeamGet(params) => reply::<method::TeamGet>(team::get(daemon, params).await),
        Call::TeamSet(params) => reply::<method::TeamSet>(team::set(daemon, params).await),
        Call::TeamJobs(()) => reply::<method::TeamJobs>(Ok(team::jobs(daemon))),
        Call::TeamPause(params) => reply::<method::TeamPause>(team::pause(daemon, params).await),
        Call::TeamResume(params) => reply::<method::TeamResume>(team::resume(daemon, params).await),
        Call::TeamCancel(params) => reply::<method::TeamCancel>(team::cancel(daemon, params).await),
        Call::TeamReply(params) => reply::<method::TeamReply>(team::reply(daemon, params).await),
        Call::TeamReport(params) => reply::<method::TeamReport>(team::report(daemon, params).await),
        Call::TeamClean(params) => reply::<method::TeamClean>(team::clean(daemon, params).await),
        Call::TeamTranscriptGet(params) => {
            reply::<method::TeamTranscriptGet>(team::transcript(daemon, params).await)
        }
        Call::TeamAddImage(params) => {
            reply::<method::TeamAddImage>(team::add_image(daemon, params).await)
        }
        Call::TeamSteer(params) => reply::<method::TeamSteer>(team::steer(daemon, params).await),
        Call::TeamDelete(params) => reply::<method::TeamDelete>(team::delete(daemon, params).await),
        Call::TeamAdopt(params) => reply::<method::TeamAdopt>(team::adopt(daemon, params).await),
        Call::TeamNotifications(()) => {
            reply::<method::TeamNotifications>(Ok(team::notifications(daemon).await))
        }
        Call::TeamNotifiedMark(params) => {
            team::notified(daemon, params).await;
            reply::<method::TeamNotifiedMark>(Ok(()))
        }
        Call::TeamCreate(params) => reply::<method::TeamCreate>(team::create(daemon, params).await),
        Call::TeamUpdate(params) => reply::<method::TeamUpdate>(team::update(daemon, params).await),
        Call::TeamMove(params) => reply::<method::TeamMove>(team::move_task(daemon, params).await),
        Call::TeamAccept(params) => reply::<method::TeamAccept>(team::accept(daemon, params).await),
        Call::TeamSendBack(params) => {
            reply::<method::TeamSendBack>(team::send_back(daemon, params).await)
        }
        Call::TeamRetry(params) => reply::<method::TeamRetry>(team::retry(daemon, params).await),
        Call::TeamReassign(params) => {
            reply::<method::TeamReassign>(team::reassign(daemon, params).await)
        }
        Call::TeamAnswerQuestion(params) => {
            reply::<method::TeamAnswerQuestion>(team::answer(daemon, params).await)
        }
        Call::TeamHistory(params) => {
            reply::<method::TeamHistory>(team::history(daemon, params).await)
        }
        Call::TeamSetFactory(params) => {
            reply::<method::TeamSetFactory>(team::set_factory(daemon, params).await)
        }
        Call::TeamWatchingSet(params) => {
            reply::<method::TeamWatchingSet>(team::watching(daemon, params))
        }
        Call::TeamAcceptances(()) => {
            reply::<method::TeamAcceptances>(Ok(team::acceptances(daemon)))
        }
        Call::TeamRests(()) => reply::<method::TeamRests>(Ok(team::rests(daemon).await)),
        Call::TeamEndRest(params) => {
            reply::<method::TeamEndRest>(team::end_rest(daemon, params).await)
        }
        Call::TeamQuota(()) => reply::<method::TeamQuota>(Ok(team::quota(daemon).await)),
        Call::TeamProjects(params) => {
            reply::<method::TeamProjects>(team::projects(daemon, params).await)
        }
        Call::TeamSetProject(params) => {
            reply::<method::TeamSetProject>(team::set_project(daemon, params).await)
        }
        Call::TeamReviewPolicyGet(params) => {
            reply::<method::TeamReviewPolicyGet>(team::review_policy(daemon, params).await)
        }
        Call::TeamSetReviewPolicy(params) => {
            reply::<method::TeamSetReviewPolicy>(team::set_review_policy(daemon, params).await)
        }
        Call::TeamSetRisk(params) => {
            reply::<method::TeamSetRisk>(team::set_risk(daemon, params).await)
        }
        Call::TeamAgents(()) => reply::<method::TeamAgents>(team::agents(daemon).await),
        Call::TeamDetectAgents(()) => {
            reply::<method::TeamDetectAgents>(Ok(team::detect_agents(daemon).await))
        }
        Call::TeamAgentCatalog(()) => reply::<method::TeamAgentCatalog>(Ok(team::agent_catalog())),
        Call::TeamAddAgent(params) => {
            reply::<method::TeamAddAgent>(team::add_agent(daemon, params).await)
        }
        Call::TeamUpdateAgent(params) => {
            reply::<method::TeamUpdateAgent>(team::update_agent(daemon, params).await)
        }
        Call::TeamRemoveAgent(params) => {
            reply::<method::TeamRemoveAgent>(team::remove_agent(daemon, params).await)
        }
        Call::TeamCheckAgent(params) => {
            reply::<method::TeamCheckAgent>(team::check_agent(daemon, params).await)
        }
        Call::TeamAgentOptions(params) => {
            reply::<method::TeamAgentOptions>(team::agent_options(daemon, params).await)
        }
        Call::TeamHandoffGet(params) => {
            reply::<method::TeamHandoffGet>(team::roles::handlers::handoff(daemon, params).await)
        }
        Call::TeamRelatedGet(params) => {
            reply::<method::TeamRelatedGet>(team::roles::handlers::related(daemon, params).await)
        }
        Call::TeamsList(()) => reply::<method::TeamsList>(teams::list(daemon).await),
        Call::TeamsCreate(params) => {
            reply::<method::TeamsCreate>(teams::create(daemon, params).await)
        }
        Call::TeamsUpdate(params) => {
            reply::<method::TeamsUpdate>(teams::update(daemon, params).await)
        }
        Call::TeamsDelete(params) => {
            reply::<method::TeamsDelete>(teams::delete(daemon, params).await)
        }
        Call::TeamsAddRole(params) => {
            reply::<method::TeamsAddRole>(teams::add_role(daemon, params).await)
        }
        Call::TeamsUpdateRole(params) => {
            reply::<method::TeamsUpdateRole>(teams::update_role(daemon, params).await)
        }
        Call::TeamsRemoveRole(params) => {
            reply::<method::TeamsRemoveRole>(teams::remove_role(daemon, params).await)
        }
        Call::TeamsMoveRole(params) => {
            reply::<method::TeamsMoveRole>(teams::move_role(daemon, params).await)
        }
        Call::TeamsSetRoleImage(params) => {
            reply::<method::TeamsSetRoleImage>(teams::set_role_image(daemon, params).await)
        }
        Call::TeamsRoleImage(params) => {
            reply::<method::TeamsRoleImage>(teams::role_image(daemon, params).await)
        }
        Call::TeamsSetMembers(params) => {
            reply::<method::TeamsSetMembers>(teams::set_members(daemon, params).await)
        }
        Call::TeamsMemoryGet(params) => {
            reply::<method::TeamsMemoryGet>(teams::memory(daemon, params).await)
        }
        Call::TeamsSetMemory(params) => {
            reply::<method::TeamsSetMemory>(teams::set_memory(daemon, params).await)
        }
        Call::TeamsProjects(params) => {
            reply::<method::TeamsProjects>(teams_checks::projects(daemon, params).await)
        }
        Call::TeamsSetProject(params) => {
            reply::<method::TeamsSetProject>(teams_checks::set_project(daemon, params).await)
        }
        Call::TeamsReviewPolicyGet(params) => {
            reply::<method::TeamsReviewPolicyGet>(teams_checks::review_policy(daemon, params).await)
        }
        Call::TeamsSetReviewPolicy(params) => reply::<method::TeamsSetReviewPolicy>(
            teams_checks::set_review_policy(daemon, params).await,
        ),
        Call::TeamsCreateTasks(params) => reply::<method::TeamsCreateTasks>(
            team::roles::handlers::create_tasks(daemon, params).await,
        ),
        Call::TeamsWorkers(()) => {
            reply::<method::TeamsWorkers>(team::roles::handlers::workers(daemon).await)
        }
        Call::TeamsHoldWorker(params) => reply::<method::TeamsHoldWorker>(
            team::roles::handlers::hold_worker(daemon, params).await,
        ),
        Call::TeamsActivity(params) => {
            reply::<method::TeamsActivity>(team::roles::handlers::activity(daemon, params).await)
        }
        Call::TeamsGoals(params) => reply::<method::TeamsGoals>(lead::goals(daemon, params).await),
        Call::TeamsStartGoal(params) => {
            reply::<method::TeamsStartGoal>(lead::start_goal(daemon, params).await)
        }
        Call::TeamsOpenGoal(params) => {
            reply::<method::TeamsOpenGoal>(lead::open_goal(daemon, params).await)
        }
        Call::TeamsUpdateGoal(params) => {
            reply::<method::TeamsUpdateGoal>(lead::update_goal(daemon, params).await)
        }
        Call::TeamsProfiles(()) => {
            reply::<method::TeamsProfiles>(teams_profiles::profiles(daemon).await)
        }
        Call::TeamsSetProfile(params) => {
            reply::<method::TeamsSetProfile>(teams_profiles::set_profile(daemon, params).await)
        }
        Call::TeamsSetDispatchPolicy(params) => reply::<method::TeamsSetDispatchPolicy>(
            teams_dispatch::set_dispatch_policy(daemon, params).await,
        ),
        Call::TeamsSetRoleKinds(params) => {
            reply::<method::TeamsSetRoleKinds>(teams_dispatch::set_role_kinds(daemon, params).await)
        }
        Call::TeamsSuggestions(params) => {
            reply::<method::TeamsSuggestions>(teams_dispatch::suggestions(daemon, params).await)
        }
        Call::TeamsActOnSuggestion(params) => reply::<method::TeamsActOnSuggestion>(
            teams_dispatch::act_on_suggestion(daemon, params).await,
        ),
        Call::TeamsPlaceTask(params) => {
            reply::<method::TeamsPlaceTask>(team::dispatch::place_task(daemon, params).await)
        }
        Call::TeamsIntegrations(params) => reply::<method::TeamsIntegrations>(
            teams_integration::integrations(daemon, params).await,
        ),
        Call::TeamsLandGoal(params) => {
            reply::<method::TeamsLandGoal>(teams_integration::land_goal(daemon, params).await)
        }
        Call::TeamsRetryMerge(params) => {
            reply::<method::TeamsRetryMerge>(teams_integration::retry_merge(daemon, params).await)
        }
        Call::TeamsGoalMatrices(params) => {
            reply::<method::TeamsGoalMatrices>(teams_matrix::goal_matrices(daemon, params).await)
        }
        Call::TeamsSetGoalMatrix(params) => {
            reply::<method::TeamsSetGoalMatrix>(teams_matrix::set_goal_matrix(daemon, params).await)
        }
        Call::TeamsOutcomes(params) => {
            reply::<method::TeamsOutcomes>(teams_outcomes::outcomes(daemon, params).await)
        }
        Call::HostStop(()) => reply::<method::HostStop>(mcp::host_stop(daemon)),
        Call::SshServerList(()) => reply::<method::SshServerList>(daemon.ssh_servers.list().await),
        Call::SshServerAdd(params) => {
            reply::<method::SshServerAdd>(daemon.ssh_servers.add(params).await)
        }
        Call::SshServerUpdate(params) => {
            reply::<method::SshServerUpdate>(daemon.ssh_servers.update(params).await)
        }
        Call::SshServerRemove(params) => {
            reply::<method::SshServerRemove>(daemon.ssh_servers.remove(params.server).await)
        }
        Call::SshServerSetAccess(params) => {
            reply::<method::SshServerSetAccess>(daemon.ssh_servers.set_access(params).await)
        }
        Call::SshServerTest(params) => {
            reply::<method::SshServerTest>(daemon.ssh_servers.test(params).await)
        }
        Call::SshServerInstallKey(params) => {
            reply::<method::SshServerInstallKey>(daemon.ssh_servers.install_key(params).await)
        }
        Call::SshServerScanConfig(()) => {
            reply::<method::SshServerScanConfig>(daemon.ssh_servers.scan_config().await)
        }
        Call::SshServerImport(params) => {
            reply::<method::SshServerImport>(daemon.ssh_servers.import(params).await)
        }
        Call::SshServerActivityList(()) => {
            reply::<method::SshServerActivityList>(daemon.ssh_servers.activity().await)
        }
        Call::SshServerCloseForward(params) => {
            reply::<method::SshServerCloseForward>(daemon.ssh_servers.close_forward(&params.id))
        }
        Call::ChatHostList(params) => {
            reply::<method::ChatHostList>(chat_host::list(daemon, params).await)
        }
        Call::ChatHostCreate(params) => {
            reply::<method::ChatHostCreate>(chat_host::create(daemon, params, client_version).await)
        }
        Call::ChatHostUpdate(params) => {
            reply::<method::ChatHostUpdate>(chat_host::update(daemon, params).await)
        }
        Call::ChatHostEnd(params) => {
            reply::<method::ChatHostEnd>(chat_host::end(daemon, params).await)
        }
        Call::ChatHostPutImage(params) => {
            reply::<method::ChatHostPutImage>(chat_host::put_image(daemon, params).await)
        }
        Call::ChatHostImageGet(params) => {
            reply::<method::ChatHostImageGet>(chat_host::image(daemon, params).await)
        }
        Call::ChatHostDropImage(params) => {
            reply::<method::ChatHostDropImage>(chat_host::drop_image(daemon, params).await)
        }
        Call::RemoteStatusGet(()) => reply::<method::RemoteStatusGet>(remote::status(daemon).await),
        Call::RemoteSetEnabled(params) => {
            reply::<method::RemoteSetEnabled>(remote::set_enabled(daemon, params, client).await)
        }
        Call::RemoteReconnect(()) => {
            reply::<method::RemoteReconnect>(remote::reconnect(daemon).await)
        }
        Call::RemotePairBegin(()) => {
            reply::<method::RemotePairBegin>(remote::pair_begin(daemon, caller).await)
        }
        Call::RemotePairCancel(()) => {
            reply::<method::RemotePairCancel>(remote::pair_cancel(daemon, client).await)
        }
        Call::RemotePairAnswer(params) => {
            reply::<method::RemotePairAnswer>(remote::pair_answer(daemon, params, caller).await)
        }
        Call::RemotePhoneSet(params) => {
            reply::<method::RemotePhoneSet>(remote::phone_set(daemon, params, client).await)
        }
        Call::RemotePhoneRemove(params) => {
            reply::<method::RemotePhoneRemove>(remote::phone_remove(daemon, params, client).await)
        }
        Call::RemoteNoticeDismiss(params) => reply::<method::RemoteNoticeDismiss>(
            remote::notice_dismiss(daemon, params, client).await,
        ),
        Call::RemotePhoneSignOut(params) => reply::<method::RemotePhoneSignOut>(
            remote::phone_sign_out(daemon, params, client).await,
        ),
        Call::RemoteActivityList(params) => {
            reply::<method::RemoteActivityList>(remote::activity(daemon, params).await)
        }
        Call::ChatGreet(params) => {
            reply::<method::ChatGreet>(Ok(chat::hello(daemon, connection, params)))
        }
        Call::ChatList(params) => reply::<method::ChatList>(chat::list(daemon, params).await),
        Call::ChatItems(params) => {
            reply::<method::ChatItems>(chat::items(daemon, connection, params).await)
        }
        Call::ChatItemText(params) => {
            reply::<method::ChatItemText>(chat::item_text(daemon, connection, params).await)
        }
        Call::ChatImageGet(params) => {
            reply::<method::ChatImageGet>(chat::image(daemon, params).await)
        }
        Call::ChatAddImage(params) => {
            reply::<method::ChatAddImage>(chat::add_image(daemon, connection, &params))
        }
        Call::ChatStart(params) => {
            reply::<method::ChatStart>(chat::start(daemon, connection, params).await)
        }
        Call::ChatCommandSend(params) => {
            reply::<method::ChatCommandSend>(chat::command(daemon, connection, params).await)
        }
        Call::ChatSeen(params) => reply::<method::ChatSeen>(chat::seen(daemon, params).await),
        Call::ChatDesktopGet(params) => {
            reply::<method::ChatDesktopGet>(chat::desktop(daemon, connection, params).await)
        }
        Call::ChatDesktopCommandSend(params) => reply::<method::ChatDesktopCommandSend>(
            chat::desktop_command(daemon, connection, params).await,
        ),
        Call::ChatAsk(params) => {
            reply::<method::ChatAsk>(chat::ask(daemon, connection, params).await)
        }
        Call::ChatRunningTasksGet(params) => {
            reply::<method::ChatRunningTasksGet>(chat::running_tasks(daemon, connection, &params))
        }
    }
}

fn reply<M: Method>(result: Result<M::Output, ApiError>) -> Result<Value, ApiError> {
    serde_json::to_value(result?).map_err(api)
}

pub(crate) fn decode_error(error: DecodeError) -> ApiError {
    match error {
        DecodeError::UnknownMethod(method) => {
            ApiError::invalid_request(format!("unknown method {method:?}"))
                .with_param("method", method)
        }
        DecodeError::Params { method, source } => {
            ApiError::invalid_request(format!("invalid parameters for {method}: {source}"))
                .with_param("method", method)
        }
    }
}
