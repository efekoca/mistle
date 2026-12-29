// The window around the page. Everything it hears goes to the Rust side, which decides.

#include "bridge.h"

#include <QApplication>
#include <QBuffer>
#include <QClipboard>
#include <QCloseEvent>
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusVariant>
#include <QDesktopServices>
#include <QFile>
#include <QFileDialog>
#include <QIcon>
#include <QImage>
#include <QMessageBox>
#include <QPointer>
#include <QScreen>
#include <QSocketNotifier>
#include <QStandardPaths>
#include <QStyle>
#include <QUrl>
#include <QWebChannel>
#include <QWebEngineNewWindowRequest>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineScript>
#include <QWebEngineScriptCollection>
#include <QWebEngineSettings>
#include <QWebEngineUrlRequestJob>
#include <QWebEngineUrlScheme>
#include <QWebEngineUrlSchemeHandler>
#include <QWebEngineView>
#include <QWindow>

#include <csignal>
#include <mutex>
#include <sys/eventfd.h>
#include <unistd.h>

extern "C" {
struct Text {
    const char *at;
    size_t length;
};

struct Hooks {
    void *context;
    void (*said)(void *context, Text message);
    void (*asked)(void *context, Text path, void *job);
    void (*link)(void *context, Text url);
    void (*picked)(void *context, Text path);
    void (*seen)(void *context, bool visible);
    void (*looks)(void *context, bool dark, bool still);
    void (*woken)(void *context);
};

struct Start {
    Text url;
    Text shim;
};
}

namespace {

constexpr int WIDTH = 520;
constexpr int HEIGHT = 760;
constexpr int LEAST_HEIGHT = 420;
constexpr int MARGIN = 48;

Hooks hooks;

QString string(Text text) { return QString::fromUtf8(text.at, qsizetype(text.length)); }

QByteArray bytes(Text text) { return QByteArray(text.at, qsizetype(text.length)); }

template <typename Hook, typename... More>
void tell(Hook hook, const QString &text, More... more) {
    const QByteArray utf8 = text.toUtf8();
    hook(hooks.context, Text{utf8.constData(), size_t(utf8.size())}, more...);
}

// A setting of the desktop's, whichever desktop it is; nothing where that doesn't have it.
QVariant desktop_setting(const char *group, const char *key) {
    auto call = QDBusMessage::createMethodCall(
        QStringLiteral("org.freedesktop.portal.Desktop"),
        QStringLiteral("/org/freedesktop/portal/desktop"),
        QStringLiteral("org.freedesktop.portal.Settings"), QStringLiteral("Read"));
    call << QString::fromLatin1(group) << QString::fromLatin1(key);
    const QDBusMessage answer =
        QDBusConnection::sessionBus().call(call, QDBus::Block, /*timeout*/ 2000);
    QVariant value =
        answer.type() == QDBusMessage::ReplyMessage ? answer.arguments().value(0) : QVariant();
    while (value.canConvert<QDBusVariant>())
        value = value.value<QDBusVariant>().variant();
    return value;
}

// Older versions of Qt can't tell, and newer ones not on every desktop.
bool is_dark() {
    switch (desktop_setting("org.freedesktop.appearance", "color-scheme").toUInt()) {
    case 1:
        return true;
    case 2:
        return false;
    default:
        return QGuiApplication::palette().color(QPalette::Window).lightness() < 128;
    }
}

bool is_still(const QStyle *style) {
    const QVariant moves = desktop_setting("org.gnome.desktop.interface", "enable-animations");
    return (moves.isValid() && !moves.toBool()) ||
           style->styleHint(QStyle::SH_Widget_Animation_Duration) == 0;
}

class Files final : public QWebEngineUrlSchemeHandler {
    void requestStarted(QWebEngineUrlRequestJob *job) override {
        tell(hooks.asked, job->requestUrl().path(), static_cast<void *>(job));
    }
};

class Page final : public QWebEnginePage {
public:
    Page(QWebEngineProfile *profile, const QUrl &home) : QWebEnginePage(profile), m_home(home) {
        connect(this, &QWebEnginePage::newWindowRequested,
                [](QWebEngineNewWindowRequest &request) {
                    tell(hooks.link, request.requestedUrl().toString());
                });
    }

private:
    bool acceptNavigationRequest(const QUrl &url, NavigationType, bool) override {
        if (url.scheme() == m_home.scheme() && url.host() == m_home.host())
            return true;
        tell(hooks.link, url.toString());
        return false;
    }

    void javaScriptConsoleMessage(JavaScriptConsoleMessageLevel level, const QString &message,
                                  int line, const QString &source) override {
        if (level == ErrorMessageLevel)
            qWarning().noquote() << source << line << message;
    }

    const QUrl m_home;
};

class View final : public QWebEngineView {
public:
    explicit View(QWebEnginePage *page) : QWebEngineView(page) {
        setWindowTitle(QStringLiteral("Mistle"));
        setContextMenuPolicy(Qt::NoContextMenu);
        fit(QSize(WIDTH, HEIGHT));
    }

    // The window keeps its width; the page scrolls.
    void fit(QSize wanted) {
        const int most = screen()->availableGeometry().height() - MARGIN;
        setMinimumHeight(0);
        setFixedWidth(wanted.width());
        setMinimumHeight(qMin(LEAST_HEIGHT, most));
        resize(wanted.width(), qMin(wanted.height(), most));
    }

    void watch() {
        winId();
        windowHandle()->installEventFilter(this);
    }

    void looks() {
        const bool dark = is_dark();
        const bool still = is_still(style());
        page()->setBackgroundColor(dark ? QColor(0x12, 0x21, 0x35) : QColor(0xf1, 0xf4, 0xf9));
        hooks.looks(hooks.context, dark, still);
    }

private:
    bool eventFilter(QObject *object, QEvent *event) override {
        if (object == windowHandle() && event->type() == QEvent::Expose)
            hooks.seen(hooks.context, windowHandle()->isExposed());
        return QWebEngineView::eventFilter(object, event);
    }

    void changeEvent(QEvent *event) override {
        QWebEngineView::changeEvent(event);
        const bool looks_change =
            event->type() == QEvent::StyleChange || event->type() == QEvent::PaletteChange;
        if (looks_change && isVisible())
            looks();
    }

    void closeEvent(QCloseEvent *event) override {
        QWebEngineView::closeEvent(event);
        QCoreApplication::quit();
    }
};

QPointer<View> view;

// What a waking thread may post to; nothing before the window's loop and after it.
std::mutex gate;
QObject *loop = nullptr;

// Rings when the session ends or a new version wants the window gone.
int bell = -1;

void ring(int) {
    const uint64_t one = 1;
    // Only a bell that already rings refuses it.
    [[maybe_unused]] const ssize_t rang = write(bell, &one, sizeof one);
}

void open_gate(QObject *to) {
    const std::lock_guard<std::mutex> hold(gate);
    loop = to;
}

} // namespace

extern "C" {

// Any thread: has `woken` called on the window's.
void home_wake() {
    const std::lock_guard<std::mutex> hold(gate);
    if (loop)
        QMetaObject::invokeMethod(
            loop, [] { hooks.woken(hooks.context); }, Qt::QueuedConnection);
}

int home_run(const Hooks *to, const Start *start) {
    hooks = *to;
    const QUrl home(string(start->url));
    QWebEngineUrlScheme scheme(home.scheme().toLatin1());
    scheme.setSyntax(QWebEngineUrlScheme::Syntax::Host);
    scheme.setFlags(QWebEngineUrlScheme::SecureScheme | QWebEngineUrlScheme::CorsEnabled);
    QWebEngineUrlScheme::registerScheme(scheme);

    static int argc = 1;
    static char name[] = "mistle-home";
    static char *argv[] = {name, nullptr};
    QApplication app(argc, argv);
    // Through X the desktop knows the window by this one.
    QApplication::setApplicationName(QStringLiteral("Mistle"));
    QGuiApplication::setDesktopFileName(QStringLiteral("app.getmistle.mistle"));
    // An AppImage isn't in the desktop's icon theme.
    const QString own = QCoreApplication::applicationDirPath() +
                        QStringLiteral("/../share/icons/hicolor/256x256/apps/") +
                        QGuiApplication::desktopFileName() + QStringLiteral(".png");
    QGuiApplication::setWindowIcon(
        QIcon::fromTheme(QGuiApplication::desktopFileName(), QIcon(own)));

    // Without a name, it keeps nothing on the disk.
    QWebEngineProfile profile;
    Files files;
    profile.installUrlSchemeHandler(home.scheme().toLatin1(), &files);
    profile.setHttpCacheType(QWebEngineProfile::NoCache);

    Page page(&profile, home);
    Bridge bridge([](const QString &message) { tell(hooks.said, message); });
    QWebChannel channel;
    channel.registerObject(QStringLiteral("bridge"), &bridge);
    page.setWebChannel(&channel);
    QFile library(QStringLiteral(":/qtwebchannel/qwebchannel.js"));
    if (!library.open(QIODevice::ReadOnly))
        qWarning("Qt has no web channel for the page");
    QWebEngineScript shim;
    shim.setInjectionPoint(QWebEngineScript::DocumentCreation);
    shim.setWorldId(QWebEngineScript::MainWorld);
    shim.setSourceCode(QString::fromUtf8(library.readAll()) + QLatin1Char('\n') +
                       string(start->shim));
    page.scripts().insert(shim);

    view = new View(&page);
    view->watch();
    view->looks();
    bridge.changed = [] {
        if (view)
            view->looks();
    };
    QDBusConnection::sessionBus().connect(
        QString(), QStringLiteral("/org/freedesktop/portal/desktop"),
        QStringLiteral("org.freedesktop.portal.Settings"), QStringLiteral("SettingChanged"),
        &bridge, SLOT(setting_changed()));
    QObject::connect(&page, &QWebEnginePage::loadFinished, view, [](bool) { view->show(); });
    QObject::connect(&page, &QWebEnginePage::renderProcessTerminated, view,
                     [](QWebEnginePage::RenderProcessTerminationStatus status, int) {
                         if (status != QWebEnginePage::NormalTerminationStatus)
                             QCoreApplication::exit(1);
                     });
    page.load(home);
    open_gate(&app);
    // For whatever came before the gate was open.
    home_wake();
    bell = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
    QSocketNotifier ending(bell, QSocketNotifier::Read);
    QObject::connect(&ending, &QSocketNotifier::activated, &app, [] { QCoreApplication::exit(); });
    // The web engine sets these back when it starts, so this comes after it.
    for (const int end : {SIGTERM, SIGINT, SIGHUP})
        signal(end, ring);
    const int code = QApplication::exec();
    open_gate(nullptr);
    // The page has to go before its profile.
    delete view;
    return code;
}

void home_reply(void *job, const char *kind, Text body) {
    auto *request = static_cast<QWebEngineUrlRequestJob *>(job);
    if (!kind) {
        request->fail(QWebEngineUrlRequestJob::UrlNotFound);
        return;
    }
    auto *buffer = new QBuffer(request);
    buffer->setData(bytes(body));
    buffer->open(QIODevice::ReadOnly);
    request->reply(kind, buffer);
}

void home_post(Text json) {
    if (view)
        view->page()->runJavaScript(
            QStringLiteral(
                "chrome.webview.dispatchEvent(new MessageEvent(\"message\", { data: %1 }))")
                .arg(string(json)));
}

void home_close() {
    if (view)
        view->close();
}

void home_raise(Text token) {
    if (!view)
        return;
    if (token.length)
        qputenv("XDG_ACTIVATION_TOKEN", bytes(token));
    view->setWindowState(view->windowState() & ~Qt::WindowMinimized);
    view->show();
    view->raise();
    view->activateWindow();
}

// 0 for the page as it is, 1 for a large picture, 2 for the whole screen.
void home_preview(int mode) {
    if (!view)
        return;
    static QSize before;
    if (view->isFullScreen())
        view->showNormal();
    else if (view->width() == WIDTH)
        before = view->size();
    if (mode == 0) {
        view->fit(before.isValid() ? before : QSize(WIDTH, HEIGHT));
        return;
    }
    const QSize room = view->screen()->availableSize();
    const int width =
        qMax(WIDTH, qMin(1280, qMin(room.width() - 80, (room.height() - 156) * 16 / 9)));
    view->fit(QSize(width, width * 9 / 16 + 76));
    if (mode == 2) {
        view->setMaximumWidth(QWIDGETSIZE_MAX);
        view->showFullScreen();
    }
}

void home_copy(Text text) { QGuiApplication::clipboard()->setText(string(text)); }

bool home_copy_picture(Text png) {
    const QImage picture = QImage::fromData(bytes(png), "PNG");
    if (picture.isNull())
        return false;
    QGuiApplication::clipboard()->setImage(picture);
    return true;
}

void home_paste(void *context, void (*got)(void *context, Text text)) {
    const QByteArray text = QGuiApplication::clipboard()->text().toUtf8();
    got(context, Text{text.constData(), size_t(text.size())});
}

// Answers through `picked`, with nothing when the user thinks better of it.
void home_pick(Text title, Text filter, Text name) {
    auto *dialog = new QFileDialog(view, string(title));
    dialog->setAttribute(Qt::WA_DeleteOnClose);
    dialog->setAcceptMode(QFileDialog::AcceptSave);
    dialog->setNameFilter(string(filter));
    const QString kind = string(name).section(QLatin1Char('.'), -1);
    dialog->setDefaultSuffix(kind);
    dialog->setDirectory(QStandardPaths::writableLocation(
        kind == QLatin1String("mp4") ? QStandardPaths::MoviesLocation
                                     : QStandardPaths::PicturesLocation));
    dialog->selectFile(string(name));
    QObject::connect(dialog, &QFileDialog::finished, view, [dialog](int result) {
        const QStringList files = dialog->selectedFiles();
        tell(hooks.picked, result && !files.isEmpty() ? files.first() : QString());
    });
    dialog->open();
}

// Opens an address, or the file at a path.
bool home_open(Text what) {
    const QString at = string(what);
    return QDesktopServices::openUrl(at.startsWith(QLatin1Char('/')) ? QUrl::fromLocalFile(at)
                                                                     : QUrl(at));
}

// Shows a file in the file manager.
bool home_reveal(Text path) {
    const QUrl file = QUrl::fromLocalFile(string(path));
    auto call = QDBusMessage::createMethodCall(
        QStringLiteral("org.freedesktop.FileManager1"),
        QStringLiteral("/org/freedesktop/FileManager1"),
        QStringLiteral("org.freedesktop.FileManager1"), QStringLiteral("ShowItems"));
    call << QStringList(file.toString()) << QString();
    if (QDBusConnection::sessionBus().call(call).type() != QDBusMessage::ErrorMessage)
        return true;
    return QDesktopServices::openUrl(file.adjusted(QUrl::RemoveFilename));
}
}
