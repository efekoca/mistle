#pragma once

#include <QObject>
#include <QString>

#include <functional>

// What the page can reach.
class Bridge final : public QObject {
    Q_OBJECT

public:
    explicit Bridge(std::function<void(const QString &)> said) : m_said(std::move(said)) {}

    Q_INVOKABLE void say(const QString &message) { m_said(message); }

private:
    std::function<void(const QString &)> m_said;
};
