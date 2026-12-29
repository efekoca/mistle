#pragma once

#include <QObject>
#include <QString>

#include <functional>

// What the page can reach, and what the desktop says.
class Bridge final : public QObject {
    Q_OBJECT

public:
    explicit Bridge(std::function<void(const QString &)> said) : m_said(std::move(said)) {}

    Q_INVOKABLE void say(const QString &message) { m_said(message); }

    Q_SLOT void setting_changed() { changed(); }

    std::function<void()> changed;

private:
    std::function<void(const QString &)> m_said;
};
