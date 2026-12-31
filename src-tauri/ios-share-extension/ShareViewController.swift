import UIKit
import UniformTypeIdentifiers

@objc(ShareViewController)
final class ShareViewController: UIViewController {
    private var started = false
    private var didFinish = false
    private let statusLabel = UILabel()
    private let spinner = UIActivityIndicatorView(style: .medium)
    private let btnRow = UIStackView()
    private let openBtn = UIButton(type: .system)
    private let closeBtn = UIButton(type: .system)
    private var pendingHostURL: URL?

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor.black.withAlphaComponent(0.45)

        let card = UIView()
        card.backgroundColor = UIColor(red: 0.09, green: 0.12, blue: 0.20, alpha: 0.96)
        card.layer.cornerRadius = 16
        card.layer.borderWidth = 1
        card.layer.borderColor = UIColor(red: 0.31, green: 0.55, blue: 1.0, alpha: 0.48).cgColor
        card.translatesAutoresizingMaskIntoConstraints = false

        spinner.color = .white
        spinner.startAnimating()
        spinner.translatesAutoresizingMaskIntoConstraints = false

        statusLabel.text = "正在导入至 CineeCatch 妙捕…"
        statusLabel.textColor = .white
        statusLabel.font = UIFont.systemFont(ofSize: 15, weight: .semibold)
        statusLabel.textAlignment = .center
        statusLabel.numberOfLines = 2
        statusLabel.translatesAutoresizingMaskIntoConstraints = false

        closeBtn.setTitle("完成", for: .normal)
        closeBtn.setTitleColor(UIColor(white: 0.85, alpha: 1.0), for: .normal)
        closeBtn.titleLabel?.font = UIFont.systemFont(ofSize: 14, weight: .medium)
        closeBtn.backgroundColor = UIColor.white.withAlphaComponent(0.1)
        closeBtn.layer.cornerRadius = 18
        closeBtn.layer.borderWidth = 1
        closeBtn.layer.borderColor = UIColor.white.withAlphaComponent(0.22).cgColor
        closeBtn.contentEdgeInsets = UIEdgeInsets(top: 8, left: 16, bottom: 8, right: 16)
        closeBtn.addTarget(self, action: #selector(handleCloseTap), for: .touchUpInside)

        openBtn.setTitle("打开 CineeCatch 妙捕", for: .normal)
        openBtn.setTitleColor(.white, for: .normal)
        openBtn.titleLabel?.font = UIFont.systemFont(ofSize: 14, weight: .semibold)
        openBtn.backgroundColor = UIColor(red: 0.26, green: 0.50, blue: 0.98, alpha: 1.0)
        openBtn.layer.cornerRadius = 18
        openBtn.contentEdgeInsets = UIEdgeInsets(top: 8, left: 18, bottom: 8, right: 18)
        openBtn.addTarget(self, action: #selector(handleManualOpenTap), for: .touchUpInside)

        btnRow.axis = .horizontal
        btnRow.alignment = .center
        btnRow.spacing = 10
        btnRow.isHidden = true
        btnRow.addArrangedSubview(closeBtn)
        btnRow.addArrangedSubview(openBtn)

        let stack = UIStackView(arrangedSubviews: [spinner, statusLabel, btnRow])
        stack.axis = .vertical
        stack.alignment = .center
        stack.spacing = 12
        stack.translatesAutoresizingMaskIntoConstraints = false

        card.addSubview(stack)
        view.addSubview(card)

        NSLayoutConstraint.activate([
            card.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            card.centerYAnchor.constraint(equalTo: view.centerYAnchor),
            card.widthAnchor.constraint(greaterThanOrEqualToConstant: 260),
            card.widthAnchor.constraint(lessThanOrEqualToConstant: 330),
            stack.topAnchor.constraint(equalTo: card.topAnchor, constant: 18),
            stack.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -18),
            stack.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 18),
            stack.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -18),
        ])
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !started else { return }
        started = true
        processSharedItems()
    }

    @objc private func handleCloseTap() {
        finishExtension()
    }

    @objc private func handleManualOpenTap() {
        guard let url = pendingHostURL else {
            finishExtension()
            return
        }
        launchHostApp(url) { [weak self] _ in
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
                self?.finishExtension()
            }
        }
    }

    private func processSharedItems() {
        let items = (extensionContext?.inputItems as? [NSExtensionItem]) ?? []
        var providers: [NSItemProvider] = []
        for item in items {
            if let atts = item.attachments {
                providers.append(contentsOf: atts)
            }
        }
        guard !providers.isEmpty else {
            finishExtension()
            return
        }

        let group = DispatchGroup()
        let lock = NSLock()
        var collected: [(String, Data)] = []
        let appGroupDir = FileManager.default
            .containerURL(forSecurityApplicationGroupIdentifier: "group.com.strilen.cineecatch")?
            .appendingPathComponent("SharedInbox", isDirectory: true)
        if let dir = appGroupDir {
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        var savedToGroupCount = 0

        let storeFile: (URL, String, Int) -> Void = { fileURL, defaultExt, index in
            let origName = fileURL.lastPathComponent
            let ext = fileURL.pathExtension.isEmpty ? defaultExt : fileURL.pathExtension
            let safeName = origName.isEmpty
                ? "IMG_\(Int(Date().timeIntervalSince1970))_\(index + 1).\(ext)"
                : origName

            // Channel A: App Group container (zero RAM for large videos when provisioned)
            if let dir = appGroupDir {
                var target = dir.appendingPathComponent(safeName)
                if FileManager.default.fileExists(atPath: target.path) {
                    let base = (safeName as NSString).deletingPathExtension
                    target = dir.appendingPathComponent("\(base)_\(index + 1).\(ext)")
                }
                if (try? FileManager.default.copyItem(at: fileURL, to: target)) != nil {
                    lock.lock()
                    savedToGroupCount += 1
                    lock.unlock()
                    return
                }
            }

            // Channel B: Zero-entitlement UIPasteboard handoff (works on 100% of Sideloadly / AltStore sideloads!)
            if let data = try? Data(contentsOf: fileURL), !data.isEmpty {
                lock.lock()
                collected.append((safeName, data))
                lock.unlock()
            }
        }

        for (index, provider) in providers.enumerated() {
            let typeId: String
            let defaultExt: String
            if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) {
                typeId = UTType.image.identifier
                defaultExt = "jpg"
            } else if provider.hasItemConformingToTypeIdentifier(UTType.movie.identifier) {
                typeId = UTType.movie.identifier
                defaultExt = "mov"
            } else if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                typeId = UTType.fileURL.identifier
                defaultExt = "bin"
            } else if provider.hasItemConformingToTypeIdentifier(UTType.data.identifier) {
                typeId = UTType.data.identifier
                defaultExt = "bin"
            } else if provider.hasItemConformingToTypeIdentifier(UTType.item.identifier) {
                typeId = UTType.item.identifier
                defaultExt = "bin"
            } else {
                continue
            }

            group.enter()
            provider.loadFileRepresentation(forTypeIdentifier: typeId) { url, _ in
                if let fileURL = url {
                    storeFile(fileURL, defaultExt, index)
                    group.leave()
                    return
                }
                provider.loadItem(forTypeIdentifier: typeId, options: nil) { item, _ in
                    defer { group.leave() }
                    if let itemURL = item as? URL {
                        storeFile(itemURL, defaultExt, index)
                    } else if let img = item as? UIImage,
                              let jpg = img.jpegData(compressionQuality: 0.94),
                              !jpg.isEmpty
                    {
                        let name = "IMG_\(Int(Date().timeIntervalSince1970))_\(index + 1).jpg"
                        lock.lock()
                        collected.append((name, jpg))
                        lock.unlock()
                    } else if let rawData = item as? Data, !rawData.isEmpty {
                        let name = "FILE_\(Int(Date().timeIntervalSince1970))_\(index + 1).\(defaultExt)"
                        lock.lock()
                        collected.append((name, rawData))
                        lock.unlock()
                    }
                }
            }
        }

        group.notify(queue: .main) { [weak self] in
            guard let self = self else { return }
            if !collected.isEmpty {
                var manifest: [[String]] = []
                var pbItem: [String: Any] = [:]
                var totalBytes = 0
                let maxPbBytes = 48 * 1024 * 1024
                var usedNames: [String: Int] = [:]
                for (idx, pair) in collected.enumerated() {
                    if totalBytes + pair.1.count > maxPbBytes && !manifest.isEmpty {
                        break
                    }
                    let keyLower = pair.0.lowercased()
                    let count = usedNames[keyLower] ?? 0
                    usedNames[keyLower] = count + 1
                    let finalName: String
                    if count == 0 {
                        finalName = pair.0
                    } else {
                        let ns = pair.0 as NSString
                        let stem = ns.deletingPathExtension
                        let ext = ns.pathExtension
                        finalName = ext.isEmpty ? "\(stem)_\(count)" : "\(stem)_\(count).\(ext)"
                    }
                    let itemUti = "com.strilen.cineecatch.file.\(idx)"
                    pbItem[itemUti] = pair.1
                    manifest.append([finalName, itemUti])
                    totalBytes += pair.1.count
                }
                if let manifestData = try? JSONSerialization.data(withJSONObject: manifest, options: []) {
                    pbItem["com.strilen.cineecatch.share-manifest"] = manifestData
                    UIPasteboard.general.setItems([pbItem], options: [:])
                }
            }

            let totalCount = savedToGroupCount + collected.count
            if totalCount > 0, let hostUrl = URL(string: "cineecatch://share-import?count=\(totalCount)") {
                self.pendingHostURL = hostUrl
                self.statusLabel.text = "已导入 \(totalCount) 个文件，正在跳转至 CineeCatch 妙捕…"
                self.launchHostApp(hostUrl) { [weak self] opened in
                    guard let self = self else { return }
                    if opened {
                        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
                            self.finishExtension()
                        }
                    } else {
                        self.showManualOpenFallback(count: totalCount)
                    }
                }
                // Fast fallback: if iOS 18–27 SpringBoard holds background openURL, reveal interactive button quickly (0.9s)
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.9) { [weak self] in
                    guard let self = self, !self.didFinish else { return }
                    self.showManualOpenFallback(count: totalCount)
                }
            } else {
                self.finishExtension()
            }
        }
    }

    private func showManualOpenFallback(count: Int) {
        spinner.stopAnimating()
        spinner.isHidden = true
        statusLabel.text = "已导入 \(count) 个文件，请轻点下方按钮跳转"
        btnRow.isHidden = false
    }

    /// iOS 18–27 ARM64e PAC-safe containing app launcher (v0.44.0 Item #7):
    /// Uses native Swift `application.open(url, options: [:])` on the responder-chain `UIApplication`
    /// instance (NO `unsafeBitCast` IMP casts that fail ARM64e pointer authentication!).
    private func launchHostApp(_ url: URL, completion: @escaping (Bool) -> Void) {
        var responder: UIResponder? = self
        while let r = responder {
            if let application = r as? UIApplication {
                application.open(url, options: [:]) { success in
                    DispatchQueue.main.async {
                        if success {
                            completion(true)
                        } else {
                            self.tryExtensionContextOpen(url, completion: completion)
                        }
                    }
                }
                return
            }
            responder = r.next
        }
        tryExtensionContextOpen(url, completion: completion)
    }

    private func tryExtensionContextOpen(_ url: URL, completion: @escaping (Bool) -> Void) {
        if let ctx = extensionContext {
            ctx.open(url) { success in
                DispatchQueue.main.async {
                    completion(success)
                }
            }
        } else {
            completion(false)
        }
    }

    private func finishExtension() {
        guard !didFinish else { return }
        didFinish = true
        extensionContext?.completeRequest(returningItems: nil, completionHandler: nil)
    }
}
