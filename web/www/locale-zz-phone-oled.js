// PhoneBox interface translations for per-device screen protection overrides (Settings › Phones). See docs/DEVELOPMENT.md for the locale checks.
// Loads after locale-zz-night.js and uses its deep merge (check-release.py parses the literal below).
window.PhoneBoxLocaleData = Object.assign(pbNightMerge(window.PhoneBoxLocaleData || {}, {
  "en": {
    "strings": {
      "s.oled.perDeviceHint": "Set pixel shift on or off and change the idle dim time for each device in Settings › Phones.",
      "s.phones.idleDim": "Dim when idle (minutes)",
      "s.phones.idleDimHint": "0 = never; blank = same as all devices",
      "s.phones.pixelShift": "Pixel shift",
      "s.phones.on": "On",
      "s.phones.off": "Off"
    }
  },
  "tr": {
    "strings": {
      "s.oled.perDeviceHint": "Ayarlar › Telefonlar bölümünde her cihaz için piksel kaydırmayı açıp kapatabilir ve karartma süresini değiştirebilirsiniz.",
      "s.phones.idleDim": "Boşta karartma (dakika)",
      "s.phones.idleDimHint": "0 = asla; boş = tüm cihazlarla aynı",
      "s.phones.pixelShift": "Piksel kaydırma",
      "s.phones.on": "Açık",
      "s.phones.off": "Kapalı"
    },
    "panel": {
      "GPU memory card": "GPU bellek kartı",
      "Double-click for CPU hardware details": "CPU donanım ayrıntıları için çift tıklayın",
      "Close CPU details": "CPU ayrıntılarını kapat",
      "CPU load": "CPU yükü",
      "Not reported": "Bildirilmedi",
      "Unavailable": "Kullanılamıyor",
      "CPU package power": "CPU paket gücü",
      "CPU cores power": "CPU çekirdek gücü",
      "CPU core voltage": "CPU çekirdek voltajı",
      "Highest core load": "En yüksek çekirdek yükü",
      "Per-core readings": "Çekirdek başına değerler",
      "Core": "Çekirdek",
      "Clock": "Saat hızı",
      "Load": "Yük",
      "CPU hardware": "CPU donanımı"
    }
  },
  "de": {
    "strings": {
      "s.oled.perDeviceHint": "Unter Einstellungen › Telefone lässt sich für jedes Gerät die Pixelverschiebung ein- oder ausschalten und die Zeit bis zum Abdunkeln ändern.",
      "s.phones.idleDim": "Bei Inaktivität dimmen (Minuten)",
      "s.phones.idleDimHint": "0 = nie; leer = wie bei allen Geräten",
      "s.phones.pixelShift": "Pixelverschiebung",
      "s.phones.on": "Ein",
      "s.phones.off": "Aus"
    },
    "panel": {
      "GPU memory card": "GPU-Speicherkarte",
      "Double-click for CPU hardware details": "Doppelklick für CPU-Hardwaredetails",
      "Close CPU details": "CPU-Details schließen",
      "CPU load": "CPU-Auslastung",
      "Not reported": "Nicht gemeldet",
      "Unavailable": "Nicht verfügbar",
      "CPU package power": "CPU-Paketleistung",
      "CPU cores power": "CPU-Kernleistung",
      "CPU core voltage": "CPU-Kernspannung",
      "Highest core load": "Höchste Kernauslastung",
      "Per-core readings": "Einzelkern-Messwerte",
      "Core": "Kern",
      "Clock": "Takt",
      "Load": "Last",
      "CPU hardware": "CPU-Hardware"
    }
  },
  "fr": {
    "strings": {
      "s.oled.perDeviceHint": "Dans Paramètres › Téléphones, activez ou désactivez le décalage des pixels et réglez le délai d’assombrissement pour chaque appareil.",
      "s.phones.idleDim": "Assombrir si inactif (minutes)",
      "s.phones.idleDimHint": "0 = jamais ; vide = comme pour tous les appareils",
      "s.phones.pixelShift": "Décalage des pixels",
      "s.phones.on": "Activé",
      "s.phones.off": "Désactivé"
    },
    "panel": {
      "GPU memory card": "Carte mémoire GPU",
      "Double-click for CPU hardware details": "Double-cliquez pour les détails matériels du CPU",
      "Close CPU details": "Fermer les détails du CPU",
      "CPU load": "Charge CPU",
      "Not reported": "Non signalé",
      "Unavailable": "Indisponible",
      "CPU package power": "Puissance du boîtier CPU",
      "CPU cores power": "Puissance des cœurs CPU",
      "CPU core voltage": "Tension du cœur CPU",
      "Highest core load": "Charge maximale d’un cœur",
      "Per-core readings": "Mesures par cœur",
      "Core": "Cœur",
      "Clock": "Fréquence",
      "Load": "Charge",
      "CPU hardware": "Matériel CPU"
    }
  },
  "es": {
    "strings": {
      "s.oled.perDeviceHint": "En Ajustes › Teléfonos, puedes activar o desactivar el desplazamiento de píxeles y cambiar el tiempo de espera para atenuar la pantalla de cada dispositivo.",
      "s.phones.idleDim": "Atenuar al estar inactivo (minutos)",
      "s.phones.idleDimHint": "0 = nunca; vacío = igual que en todos los dispositivos",
      "s.phones.pixelShift": "Desplazamiento de píxeles",
      "s.phones.on": "Activado",
      "s.phones.off": "Desactivado"
    },
    "panel": {
      "GPU memory card": "Tarjeta de memoria GPU",
      "Double-click for CPU hardware details": "Doble clic para ver detalles del hardware de CPU",
      "Close CPU details": "Cerrar detalles de CPU",
      "CPU load": "Carga de CPU",
      "Not reported": "No informado",
      "Unavailable": "No disponible",
      "CPU package power": "Potencia del paquete de CPU",
      "CPU cores power": "Potencia de núcleos de CPU",
      "CPU core voltage": "Voltaje de núcleo de CPU",
      "Highest core load": "Carga máxima de núcleo",
      "Per-core readings": "Lecturas por núcleo",
      "Core": "Núcleo",
      "Clock": "Frecuencia",
      "Load": "Carga",
      "CPU hardware": "Hardware de CPU"
    }
  },
  "it": {
    "strings": {
      "s.oled.perDeviceHint": "In Impostazioni › Telefoni puoi attivare o disattivare lo spostamento dei pixel e modificare il tempo prima dell’oscuramento per ogni dispositivo.",
      "s.phones.idleDim": "Oscura se inattivo (minuti)",
      "s.phones.idleDimHint": "0 = mai; vuoto = come per tutti i dispositivi",
      "s.phones.pixelShift": "Spostamento pixel",
      "s.phones.on": "Attivo",
      "s.phones.off": "Disattivo"
    },
    "panel": {
      "GPU memory card": "Scheda di memoria GPU",
      "Double-click for CPU hardware details": "Doppio clic per i dettagli hardware della CPU",
      "Close CPU details": "Chiudi dettagli CPU",
      "CPU load": "Carico CPU",
      "Not reported": "Non segnalato",
      "Unavailable": "Non disponibile",
      "CPU package power": "Potenza pacchetto CPU",
      "CPU cores power": "Potenza core CPU",
      "CPU core voltage": "Tensione core CPU",
      "Highest core load": "Carico massimo del core",
      "Per-core readings": "Valori per core",
      "Core": "Core",
      "Clock": "Frequenza",
      "Load": "Carico",
      "CPU hardware": "Hardware CPU"
    }
  },
  "pt": {
    "strings": {
      "s.oled.perDeviceHint": "Em Definições › Telemóveis, pode ativar ou desativar o deslocamento de píxeis e alterar o tempo até escurecer o ecrã em cada dispositivo.",
      "s.phones.idleDim": "Escurecer quando inativo (minutos)",
      "s.phones.idleDimHint": "0 = nunca; vazio = igual a todos os dispositivos",
      "s.phones.pixelShift": "Deslocação de píxeis",
      "s.phones.on": "Ligado",
      "s.phones.off": "Desligado"
    },
    "panel": {
      "GPU memory card": "Placa de memória GPU",
      "Double-click for CPU hardware details": "Clique duas vezes para detalhes de hardware da CPU",
      "Close CPU details": "Fechar detalhes da CPU",
      "CPU load": "Carga da CPU",
      "Not reported": "Não reportado",
      "Unavailable": "Indisponível",
      "CPU package power": "Energia do pacote da CPU",
      "CPU cores power": "Energia dos núcleos da CPU",
      "CPU core voltage": "Tensão do núcleo da CPU",
      "Highest core load": "Maior carga de núcleo",
      "Per-core readings": "Leituras por núcleo",
      "Core": "Núcleo",
      "Clock": "Clock",
      "Load": "Carga",
      "CPU hardware": "Hardware da CPU"
    }
  },
  "pt-BR": {
    "strings": {
      "s.oled.perDeviceHint": "Em Configurações › Telefones, você pode ativar ou desativar o deslocamento de pixels e alterar o tempo até escurecer a tela de cada dispositivo.",
      "s.phones.idleDim": "Escurecer quando inativo (minutos)",
      "s.phones.idleDimHint": "0 = nunca; vazio = igual a todos os dispositivos",
      "s.phones.pixelShift": "Deslocamento de pixels",
      "s.phones.on": "Ativado",
      "s.phones.off": "Desativado"
    },
    "panel": {
      "GPU memory card": "Placa de memória GPU",
      "Double-click for CPU hardware details": "Clique duas vezes para detalhes de hardware da CPU",
      "Close CPU details": "Fechar detalhes da CPU",
      "CPU load": "Uso da CPU",
      "Not reported": "Não informado",
      "Unavailable": "Indisponível",
      "CPU package power": "Energia do pacote da CPU",
      "CPU cores power": "Energia dos núcleos da CPU",
      "CPU core voltage": "Tensão do núcleo da CPU",
      "Highest core load": "Maior uso de núcleo",
      "Per-core readings": "Leituras por núcleo",
      "Core": "Núcleo",
      "Clock": "Clock",
      "Load": "Uso",
      "CPU hardware": "Hardware da CPU"
    }
  },
  "ro": {
    "strings": {
      "s.oled.perDeviceHint": "În Setări › Telefoane, poți activa sau dezactiva deplasarea pixelilor și poți schimba timpul până la estompare pentru fiecare dispozitiv.",
      "s.phones.idleDim": "Întunecare la inactivitate (minute)",
      "s.phones.idleDimHint": "0 = niciodată; gol = la fel ca la toate dispozitivele",
      "s.phones.pixelShift": "Deplasare pixeli",
      "s.phones.on": "Pornit",
      "s.phones.off": "Oprit"
    },
    "panel": {
      "GPU memory card": "Placă video (memorie GPU)",
      "Double-click for CPU hardware details": "Dublu clic pentru detalii hardware CPU",
      "Close CPU details": "Închide detaliile CPU",
      "CPU load": "Încărcare CPU",
      "Not reported": "Neraportat",
      "Unavailable": "Indisponibil",
      "CPU package power": "Putere pachet CPU",
      "CPU cores power": "Putere nuclee CPU",
      "CPU core voltage": "Tensiune nucleu CPU",
      "Highest core load": "Cea mai mare încărcare pe nucleu",
      "Per-core readings": "Valori per nucleu",
      "Core": "Nucleu",
      "Clock": "Frecvență",
      "Load": "Încărcare",
      "CPU hardware": "Hardware CPU"
    }
  },
  "nl": {
    "strings": {
      "s.oled.perDeviceHint": "In Instellingen › Telefoons kun je per apparaat de pixelverschuiving in- of uitschakelen en de tijd tot het dimmen aanpassen.",
      "s.phones.idleDim": "Dimmen bij inactiviteit (minuten)",
      "s.phones.idleDimHint": "0 = nooit; leeg = gelijk aan alle apparaten",
      "s.phones.pixelShift": "Pixelverschuiving",
      "s.phones.on": "Aan",
      "s.phones.off": "Uit"
    },
    "panel": {
      "GPU memory card": "GPU-geheugenkaart",
      "Double-click for CPU hardware details": "Dubbelklik voor CPU-hardwaredetails",
      "Close CPU details": "CPU-details sluiten",
      "CPU load": "CPU-belasting",
      "Not reported": "Niet gemeld",
      "Unavailable": "Niet beschikbaar",
      "CPU package power": "CPU-pakketvermogen",
      "CPU cores power": "CPU-kernvermogen",
      "CPU core voltage": "CPU-kernspanning",
      "Highest core load": "Hoogste kernbelasting",
      "Per-core readings": "Metingen per kern",
      "Core": "Kern",
      "Clock": "Klok",
      "Load": "Belasting",
      "CPU hardware": "CPU-hardware"
    }
  },
  "pl": {
    "strings": {
      "s.oled.perDeviceHint": "W Ustawieniach › Telefony możesz włączyć lub wyłączyć przesunięcie pikseli i zmienić czas do przyciemnienia dla każdego urządzenia.",
      "s.phones.idleDim": "Przyciemnianie bezczynności (minuty)",
      "s.phones.idleDimHint": "0 = nigdy; puste = tak jak na wszystkich urządzeniach",
      "s.phones.pixelShift": "Przesunięcie pikseli",
      "s.phones.on": "Włączone",
      "s.phones.off": "Wyłączone"
    },
    "panel": {
      "GPU memory card": "Karta pamięci GPU",
      "Double-click for CPU hardware details": "Kliknij dwukrotnie, aby zobaczyć szczegóły CPU",
      "Close CPU details": "Zamknij szczegóły CPU",
      "CPU load": "Obciążenie CPU",
      "Not reported": "Nie zgłoszono",
      "Unavailable": "Niedostępne",
      "CPU package power": "Moc pakietu CPU",
      "CPU cores power": "Moc rdzeni CPU",
      "CPU core voltage": "Napięcie rdzenia CPU",
      "Highest core load": "Najwyższe obciążenie rdzenia",
      "Per-core readings": "Odczyty na rdzeń",
      "Core": "Rdzeń",
      "Clock": "Taktowanie",
      "Load": "Obciążenie",
      "CPU hardware": "Sprzęt CPU"
    }
  },
  "ru": {
    "strings": {
      "s.oled.perDeviceHint": "В разделе «Настройки › Телефоны» можно включить или выключить сдвиг пикселей и изменить время до затемнения для каждого устройства.",
      "s.phones.idleDim": "Затемнение при простое (минуты)",
      "s.phones.idleDimHint": "0 = никогда; пусто = как на всех устройствах",
      "s.phones.pixelShift": "Сдвиг пикселей",
      "s.phones.on": "Вкл.",
      "s.phones.off": "Выкл."
    },
    "panel": {
      "GPU memory card": "Видеокарта (память GPU)",
      "Double-click for CPU hardware details": "Двойной щелчок для сведений об оборудовании CPU",
      "Close CPU details": "Закрыть сведения о CPU",
      "CPU load": "Загрузка CPU",
      "Not reported": "Не сообщается",
      "Unavailable": "Недоступно",
      "CPU package power": "Мощность пакета CPU",
      "CPU cores power": "Мощность ядер CPU",
      "CPU core voltage": "Напряжение ядра CPU",
      "Highest core load": "Макс. загрузка ядра",
      "Per-core readings": "Показания по ядрам",
      "Core": "Ядро",
      "Clock": "Частота",
      "Load": "Нагрузка",
      "CPU hardware": "Оборудование CPU"
    }
  },
  "el": {
    "strings": {
      "s.oled.perDeviceHint": "Στις Ρυθμίσεις › Τηλέφωνα μπορείτε να ενεργοποιήσετε ή να απενεργοποιήσετε τη μετατόπιση εικονοστοιχείων και να αλλάξετε τον χρόνο μέχρι τη μείωση της φωτεινότητας για κάθε συσκευή.",
      "s.phones.idleDim": "Μείωση φωτεινότητας σε αδράνεια (λεπτά)",
      "s.phones.idleDimHint": "0 = ποτέ· κενό = ίδιο με όλες τις συσκευές",
      "s.phones.pixelShift": "Μετατόπιση εικονοστοιχείων",
      "s.phones.on": "Ενεργό",
      "s.phones.off": "Ανενεργό"
    },
    "panel": {
      "GPU memory card": "Κάρτα μνήμης GPU",
      "Double-click for CPU hardware details": "Διπλό κλικ για λεπτομέρειες υλικού CPU",
      "Close CPU details": "Κλείσιμο λεπτομερειών CPU",
      "CPU load": "Φόρτος CPU",
      "Not reported": "Δεν αναφέρεται",
      "Unavailable": "Μη διαθέσιμο",
      "CPU package power": "Ισχύς πακέτου CPU",
      "CPU cores power": "Ισχύς πυρήνων CPU",
      "CPU core voltage": "Τάση πυρήνα CPU",
      "Highest core load": "Μέγιστος φόρτος πυρήνα",
      "Per-core readings": "Μετρήσεις ανά πυρήνα",
      "Core": "Πυρήνας",
      "Clock": "Ρολόι",
      "Load": "Φόρτος",
      "CPU hardware": "Υλικό CPU"
    }
  },
  "vi": {
    "strings": {
      "s.oled.perDeviceHint": "Trong Cài đặt › Điện thoại, bạn có thể bật hoặc tắt dịch chuyển điểm ảnh và đổi thời gian chờ làm tối màn hình cho từng thiết bị.",
      "s.phones.idleDim": "Làm mờ khi rảnh (phút)",
      "s.phones.idleDimHint": "0 = không bao giờ; để trống = giống mọi thiết bị",
      "s.phones.pixelShift": "Dịch chuyển điểm ảnh",
      "s.phones.on": "Bật",
      "s.phones.off": "Tắt"
    },
    "panel": {
      "GPU memory card": "Thẻ nhớ GPU",
      "Double-click for CPU hardware details": "Nhấp đúp để xem chi tiết phần cứng CPU",
      "Close CPU details": "Đóng chi tiết CPU",
      "CPU load": "Tải CPU",
      "Not reported": "Không báo cáo",
      "Unavailable": "Không khả dụng",
      "CPU package power": "Công suất gói CPU",
      "CPU cores power": "Công suất nhân CPU",
      "CPU core voltage": "Điện áp nhân CPU",
      "Highest core load": "Tải nhân cao nhất",
      "Per-core readings": "Số đo từng nhân",
      "Core": "Nhân",
      "Clock": "Xung nhịp",
      "Load": "Tải",
      "CPU hardware": "Phần cứng CPU"
    }
  },
  "zh": {
    "strings": {
      "s.oled.perDeviceHint": "在“设置 › 设备”中，可为每台设备单独开启或关闭像素偏移，并调整空闲变暗时间。",
      "s.phones.idleDim": "空闲自动调暗（分钟）",
      "s.phones.idleDimHint": "0 = 从不；留空 = 跟随全局设置",
      "s.phones.pixelShift": "像素防烧屏位移",
      "s.phones.on": "开启",
      "s.phones.off": "关闭"
    },
    "panel": {
      "GPU memory card": "GPU 显存卡",
      "Double-click for CPU hardware details": "双击查看 CPU 硬件详情",
      "Close CPU details": "关闭 CPU 详情",
      "CPU load": "CPU 负载",
      "Not reported": "未报告",
      "Unavailable": "不可用",
      "CPU package power": "CPU 封装功耗",
      "CPU cores power": "CPU 核心功耗",
      "CPU core voltage": "CPU 核心电压",
      "Highest core load": "最高核心负载",
      "Per-core readings": "各核心读数",
      "Core": "核心",
      "Clock": "频率",
      "Load": "负载",
      "CPU hardware": "CPU 硬件"
    }
  },
  "ja": {
    "strings": {
      "s.oled.perDeviceHint": "「設定 › デバイス」で、デバイスごとにピクセルシフトのオン・オフと、操作がないときに画面を暗くするまでの時間を設定できます。",
      "s.phones.idleDim": "待機時の減光（分）",
      "s.phones.idleDimHint": "0 = しない・空欄 = 全デバイスと同じ",
      "s.phones.pixelShift": "ピクセルシフト",
      "s.phones.on": "オン",
      "s.phones.off": "オフ"
    },
    "panel": {
      "GPU memory card": "GPU メモリカード",
      "Double-click for CPU hardware details": "ダブルクリックで CPU ハードウェア詳細を表示",
      "Close CPU details": "CPU 詳細を閉じる",
      "CPU load": "CPU 負荷",
      "Not reported": "未報告",
      "Unavailable": "利用不可",
      "CPU package power": "CPU パッケージ電力",
      "CPU cores power": "CPU コア電力",
      "CPU core voltage": "CPU コア電圧",
      "Highest core load": "最大コア負荷",
      "Per-core readings": "コア別測定値",
      "Core": "コア",
      "Clock": "クロック",
      "Load": "負荷",
      "CPU hardware": "CPU ハードウェア"
    }
  },
  "ko": {
    "strings": {
      "s.oled.perDeviceHint": "설정 › 기기에서 기기별로 픽셀 이동을 켜거나 끄고, 화면을 어둡게 하기까지의 대기 시간을 바꿀 수 있습니다.",
      "s.phones.idleDim": "유휴 시 어둡게(분)",
      "s.phones.idleDimHint": "0 = 안 함; 비워 둠 = 모든 기기와 동일",
      "s.phones.pixelShift": "픽셀 이동",
      "s.phones.on": "켜기",
      "s.phones.off": "끄기"
    },
    "panel": {
      "GPU memory card": "GPU 메모리 카드",
      "Double-click for CPU hardware details": "CPU 하드웨어 세부 정보를 보려면 두 번 클릭",
      "Close CPU details": "CPU 세부 정보 닫기",
      "CPU load": "CPU 부하",
      "Not reported": "보고되지 않음",
      "Unavailable": "사용 불가",
      "CPU package power": "CPU 패키지 전력",
      "CPU cores power": "CPU 코어 전력",
      "CPU core voltage": "CPU 코어 전압",
      "Highest core load": "최대 코어 부하",
      "Per-core readings": "코어별 측정값",
      "Core": "코어",
      "Clock": "클럭",
      "Load": "부하",
      "CPU hardware": "CPU 하드웨어"
    }
  },
  "id": {
    "strings": {
      "s.oled.perDeviceHint": "Di Pengaturan › Perangkat, Anda dapat mengaktifkan atau menonaktifkan pergeseran piksel dan mengubah waktu sebelum layar meredup untuk tiap perangkat.",
      "s.phones.idleDim": "Redup saat diam (menit)",
      "s.phones.idleDimHint": "0 = tidak pernah; kosong = sama seperti semua perangkat",
      "s.phones.pixelShift": "Geser piksel",
      "s.phones.on": "Aktif",
      "s.phones.off": "Nonaktif"
    },
    "panel": {
      "GPU memory card": "Kartu memori GPU",
      "Double-click for CPU hardware details": "Klik dua kali untuk detail perangkat keras CPU",
      "Close CPU details": "Tutup detail CPU",
      "CPU load": "Beban CPU",
      "Not reported": "Tidak dilaporkan",
      "Unavailable": "Tidak tersedia",
      "CPU package power": "Daya paket CPU",
      "CPU cores power": "Daya inti CPU",
      "CPU core voltage": "Tegangan inti CPU",
      "Highest core load": "Beban inti tertinggi",
      "Per-core readings": "Pembacaan per inti",
      "Core": "Inti",
      "Clock": "Frekuensi",
      "Load": "Beban",
      "CPU hardware": "Perangkat keras CPU"
    }
  },
  "th": {
    "strings": {
      "s.oled.perDeviceHint": "ใน การตั้งค่า › อุปกรณ์ คุณจะเปิดหรือปิดการเลื่อนพิกเซลและปรับเวลารอก่อนหรี่หน้าจอแยกตามอุปกรณ์ได้",
      "s.phones.idleDim": "หรี่หน้าจอเมื่อไม่ใช้งาน (นาที)",
      "s.phones.idleDimHint": "0 = ไม่เคย; เว้นว่าง = เหมือนทุกอุปกรณ์",
      "s.phones.pixelShift": "เลื่อนพิกเซล",
      "s.phones.on": "เปิด",
      "s.phones.off": "ปิด"
    },
    "panel": {
      "GPU memory card": "การ์ดหน่วยความจำ GPU",
      "Double-click for CPU hardware details": "ดับเบิลคลิกเพื่อดูรายละเอียดฮาร์ดแวร์ CPU",
      "Close CPU details": "ปิดรายละเอียด CPU",
      "CPU load": "โหลด CPU",
      "Not reported": "ไม่ได้รายงาน",
      "Unavailable": "ไม่พร้อมใช้งาน",
      "CPU package power": "พลังงานแพ็กเกจ CPU",
      "CPU cores power": "พลังงานคอร์ CPU",
      "CPU core voltage": "แรงดันไฟคอร์ CPU",
      "Highest core load": "โหลดคอร์สูงสุด",
      "Per-core readings": "ค่าที่อ่านได้ต่อคอร์",
      "Core": "คอร์",
      "Clock": "สัญญาณนาฬิกา",
      "Load": "โหลด",
      "CPU hardware": "ฮาร์ดแวร์ CPU"
    }
  },
  "uk": {
    "strings": {
      "s.oled.perDeviceHint": "У розділі «Налаштування › Телефони» можна ввімкнути або вимкнути зсув пікселів і змінити час до затемнення для кожного пристрою.",
      "s.phones.idleDim": "Затемнення під час простою (хвилини)",
      "s.phones.idleDimHint": "0 = ніколи; порожньо = як на всіх пристроях",
      "s.phones.pixelShift": "Зсув пікселів",
      "s.phones.on": "Увімк.",
      "s.phones.off": "Вимк."
    },
    "panel": {
      "GPU memory card": "Відеокарта (памʼять GPU)",
      "Double-click for CPU hardware details": "Двічі клацніть для деталей обладнання CPU",
      "Close CPU details": "Закрити деталі CPU",
      "CPU load": "Навантаження CPU",
      "Not reported": "Не повідомляється",
      "Unavailable": "Недоступно",
      "CPU package power": "Потужність пакета CPU",
      "CPU cores power": "Потужність ядер CPU",
      "CPU core voltage": "Напруга ядра CPU",
      "Highest core load": "Найвище навантаження ядра",
      "Per-core readings": "Показники по ядрах",
      "Core": "Ядро",
      "Clock": "Частота",
      "Load": "Навантаження",
      "CPU hardware": "Обладнання CPU"
    }
  },
  "hi": {
    "strings": {
      "s.oled.perDeviceHint": "सेटिंग्स › डिवाइस में हर डिवाइस के लिए पिक्सेल खिसकाना चालू या बंद करें और स्क्रीन मंद होने से पहले का समय बदलें।",
      "s.phones.idleDim": "निष्क्रिय होने पर मंद करें (मिनट)",
      "s.phones.idleDimHint": "0 = कभी नहीं; खाली = सभी डिवाइस जैसा",
      "s.phones.pixelShift": "पिक्सेल शिफ्ट",
      "s.phones.on": "चालू",
      "s.phones.off": "बंद"
    },
    "panel": {
      "GPU memory card": "GPU मेमोरी कार्ड",
      "Double-click for CPU hardware details": "CPU हार्डवेयर विवरण के लिए डबल-क्लिक करें",
      "Close CPU details": "CPU विवरण बंद करें",
      "CPU load": "CPU लोड",
      "Not reported": "रिपोर्ट नहीं किया गया",
      "Unavailable": "अनुपलब्ध",
      "CPU package power": "CPU पैकेज पावर",
      "CPU cores power": "CPU कोर पावर",
      "CPU core voltage": "CPU कोर वोल्टेज",
      "Highest core load": "उच्चतम कोर लोड",
      "Per-core readings": "प्रति-कोर रीडिंग",
      "Core": "कोर",
      "Clock": "क्लॉक",
      "Load": "लोड",
      "CPU hardware": "CPU हार्डवेयर"
    }
  },
  "cs": {
    "strings": {
      "s.oled.perDeviceHint": "V Nastavení › Telefony můžete pro každé zařízení zapnout nebo vypnout posun pixelů a změnit dobu do ztlumení.",
      "s.phones.idleDim": "Ztlumit při nečinnosti (minuty)",
      "s.phones.idleDimHint": "0 = nikdy; prázdné = stejně jako všechna zařízení",
      "s.phones.pixelShift": "Posun pixelů",
      "s.phones.on": "Zapnuto",
      "s.phones.off": "Vypnuto"
    },
    "panel": {
      "GPU memory card": "Grafická karta (paměť GPU)",
      "Double-click for CPU hardware details": "Dvojkliknutím zobrazíte podrobnosti o CPU",
      "Close CPU details": "Zavřít podrobnosti o CPU",
      "CPU load": "Zatížení CPU",
      "Not reported": "Neohlášeno",
      "Unavailable": "Nedostupné",
      "CPU package power": "Příkon pouzdra CPU",
      "CPU cores power": "Příkon jader CPU",
      "CPU core voltage": "Napětí jádra CPU",
      "Highest core load": "Nejvyšší zatížení jádra",
      "Per-core readings": "Hodnoty jednotlivých jader",
      "Core": "Jádro",
      "Clock": "Takt",
      "Load": "Zatížení",
      "CPU hardware": "Hardware CPU"
    }
  },
  "ar": {
    "strings": {
      "s.oled.perDeviceHint": "في الإعدادات › الهواتف، يمكنك تشغيل إزاحة البكسلات أو إيقافها وتغيير مدة الخمول قبل تعتيم الشاشة لكل جهاز.",
      "s.phones.idleDim": "تعتيم عند الخمول (دقائق)",
      "s.phones.idleDimHint": "0 = أبدًا؛ فارغ = مثل جميع الأجهزة",
      "s.phones.pixelShift": "إزاحة البكسل",
      "s.phones.on": "تشغيل",
      "s.phones.off": "إيقاف"
    },
    "panel": {
      "GPU memory card": "بطاقة ذاكرة GPU",
      "Double-click for CPU hardware details": "انقر مرتين لتفاصيل عتاد المعالج",
      "Close CPU details": "إغلاق تفاصيل المعالج",
      "CPU load": "حمل المعالج",
      "Not reported": "غير مُبلغ عنه",
      "Unavailable": "غير متاح",
      "CPU package power": "طاقة حزمة المعالج",
      "CPU cores power": "طاقة أنوية المعالج",
      "CPU core voltage": "جهد نواة المعالج",
      "Highest core load": "أعلى حمل للنواة",
      "Per-core readings": "قراءات كل نواة",
      "Core": "النواة",
      "Clock": "التردد",
      "Load": "الحمل",
      "CPU hardware": "عتاد المعالج"
    }
  },
  "zh-Hant": {
    "strings": {
      "s.oled.perDeviceHint": "在「設定 › 裝置」中，可針對每部裝置開啟或關閉像素偏移，並調整閒置時變暗的時間。",
      "s.phones.idleDim": "閒置自動調暗（分鐘）",
      "s.phones.idleDimHint": "0 = 從不；留空 = 與所有裝置相同",
      "s.phones.pixelShift": "像素防烙印位移",
      "s.phones.on": "開啟",
      "s.phones.off": "關閉"
    },
    "panel": {
      "GPU memory card": "GPU 顯示卡記憶體",
      "Double-click for CPU hardware details": "連按兩下以檢視 CPU 硬體詳細資訊",
      "Close CPU details": "關閉 CPU 詳細資訊",
      "CPU load": "CPU 負載",
      "Not reported": "未回報",
      "Unavailable": "無法使用",
      "CPU package power": "CPU 封裝功耗",
      "CPU cores power": "CPU 核心功耗",
      "CPU core voltage": "CPU 核心電壓",
      "Highest core load": "最高核心負載",
      "Per-core readings": "各核心讀數",
      "Core": "核心",
      "Clock": "時脈",
      "Load": "負載",
      "CPU hardware": "CPU 硬體"
    }
  },
  "fa": {
    "strings": {
      "s.oled.perDeviceHint": "جابه‌جایی پیکسل و مدت کم‌نور شدن در زمان بیکاری را برای هر دستگاه در تنظیمات › گوشی‌ها تنظیم کنید.",
      "s.phones.idleDim": "کم‌نور شدن هنگام بیکاری (دقیقه)",
      "s.phones.idleDimHint": "0 = هرگز؛ خالی = همانند همه دستگاه‌ها",
      "s.phones.pixelShift": "جابه‌جایی پیکسل",
      "s.phones.on": "روشن",
      "s.phones.off": "خاموش"
    },
    "panel": {
      "GPU memory card": "کارت حافظه GPU",
      "Double-click for CPU hardware details": "برای جزئیات سخت‌افزار CPU دوبار بزنید",
      "Close CPU details": "بستن جزئیات CPU",
      "CPU load": "بار CPU",
      "Not reported": "گزارش نشده",
      "Unavailable": "در دسترس نیست",
      "CPU package power": "توان کل پکیج CPU",
      "CPU cores power": "توان هسته‌های CPU",
      "CPU core voltage": "ولتاژ هسته CPU",
      "Highest core load": "بیشترین بار هسته",
      "Per-core readings": "مقادیر هر هسته",
      "Core": "هسته",
      "Clock": "فرکانس",
      "Load": "بار",
      "CPU hardware": "سخت‌افزار CPU"
    }
  }
}));
