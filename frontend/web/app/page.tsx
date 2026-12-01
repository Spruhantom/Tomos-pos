"use client";

import { FormEvent, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ApiError, api } from "@/lib/api";

type User = { id: string; email: string; display_name: string };
type Tenant = { tenant_id: string; membership_id: string; display_name: string; slug: string };
type Business = { id: string; legal_name: string; trading_name: string | null; company_number: string | null; vat_number: string | null; country_code: string; currency_code: string; timezone: string };
type Location = { id: string; name: string; location_code: string | null; address: Record<string, unknown>; is_active: boolean };
type Member = { membership_id: string; email: string; display_name: string; status: string; roles: string[] };
type Invitation = { id: string; email: string; expires_at: string; status: string };
type Role = { id: string; key: string; display_name: string; is_system: boolean; permissions: string[] };
type Permission = { key: string; description: string };
type Section = "overview" | "pos" | "catalogue" | "inventory" | "purchasing" | "invoices" | "business" | "staff" | "roles";
type ProductBarcode = { value: string; symbology: string; is_primary: boolean };
type Product = { id: string; barcode?: string | null; barcodes?: ProductBarcode[]; sku: string | null; name: string; description?: string | null; unit_price_minor: number; currency: string; tax_rate_bps: number; is_active: boolean };
type StockCountLine = { product_id: string; product_name: string; sku: string | null; barcode: string | null; expected_quantity: string; counted_quantity: string | null };
type StockCount = { id: string; location_id: string; status: string; lines: StockCountLine[] };
type StockBalance = { product_id: string; product_name: string; sku: string | null; quantity: string };
type Supplier = { id: string; name: string; contact_name: string | null; email: string | null; phone: string | null; website: string | null; address: Record<string, unknown>; notes: string | null; is_active: boolean };
type PurchaseOrderLine = { id: string; product_id: string; product_name: string; ordered_quantity: string; received_quantity: string; unit_cost_minor: number };
type PurchaseOrder = { id: string; po_number: string; supplier_id: string; supplier_name: string; location_id: string; status: string; currency_code: string; expected_delivery_date: string | null; notes: string | null; lines: PurchaseOrderLine[] };
type SupplierInvoice = { id: string; supplier_id: string; supplier_name: string; purchase_order_id: string | null; invoice_number: string; invoice_date: string; due_date: string | null; currency_code: string; status: string; payment_status: string; paid_total_minor: number; outstanding_minor: number; net_total_minor: number; tax_total_minor: number; gross_total_minor: number; supplier_stated_gross_minor: number | null; notes: string | null };
type SupplierInvoiceLine = { id: string; product_id: string; product_name: string; quantity_milli: number; unit_cost_minor: number; tax_rate_bps: number; net_amount_minor: number; tax_amount_minor: number; gross_amount_minor: number; unit_cost_variance_minor: number | null; matched: boolean };
type SupplierInvoiceDetail = SupplierInvoice & { lines: SupplierInvoiceLine[] };
type SupplierInvoicePayment = { id: string; invoice_id: string; amount_minor: number; payment_date: string; method: string; reference: string | null; notes: string | null };

type BasketLine = { product: Product; quantity: number };
type CashReceipt = { sale_id: string; payment_id: string; amount_minor: number; tendered_minor: number; change_minor: number; currency: string; status: string };
type SumUpReaderConfig = { enabled: boolean; reader_id: string | null };
type SumUpPaymentStatus = { sale_id: string; sale_status: string; payment_attempt_id: string; payment_status: string; amount_minor: number; currency: string };
type ActiveCheckout = { sale_id: string; amount_minor: number; currency: string; sale_status: string; location_id: string | null; lines: Array<{ product_id: string; name: string; sku: string | null; quantity: number; unit_price_minor: number; tax_rate_bps: number }>; payment_attempt: { id: string; status: string } | null };
type CardReceipt = { sale_id: string; payment_attempt_id: string; amount_minor: number; currency: string };
type HeldSale = { id: string; title: string; currency: string; net_minor: number; tax_minor: number; amount_minor: number; line_count: number; updated_at: string; lines: Array<{ product_id: string; name: string; sku: string | null; quantity: number; unit_price_minor: number; tax_rate_bps: number; net_minor: number; tax_minor: number; gross_minor: number }> };
type CameraBarcodeDetector = { detect: (source: HTMLVideoElement) => Promise<Array<{ rawValue: string }>> };
type CameraBarcodeDetectorConstructor = {
  new (options?: { formats?: string[] }): CameraBarcodeDetector;
  getSupportedFormats: () => Promise<string[]>;
};

declare global {
  interface Window {
    BarcodeDetector?: CameraBarcodeDetectorConstructor;
  }
}

function errorText(reason: unknown) {
  if (reason instanceof ApiError && reason.status === 401) return "Your session has expired. Sign in again.";
  return reason instanceof Error ? reason.message : "Something went wrong. Please try again.";
}

function Input({ label, value, onChange, required = false, type = "text", step, min, max }: { label: string; value: string; onChange: (value: string) => void; required?: boolean; type?: string; step?: string; min?: number; max?: number }) {
  return <label className="field"><span>{label}</span><input type={type} value={value} onChange={(event) => onChange(event.target.value)} required={required} step={step} min={min} max={max} /></label>;
}

export default function Home() {
  const [user, setUser] = useState<User | null>(null);
  const [tenants, setTenants] = useState<Tenant[]>([]);
  const [tenantId, setTenantId] = useState("");
  const [businesses, setBusinesses] = useState<Business[]>([]);
  const [businessId, setBusinessId] = useState("");
  const [locations, setLocations] = useState<Location[]>([]);
  const [members, setMembers] = useState<Member[]>([]);
  const [invitations, setInvitations] = useState<Invitation[]>([]);
  const [roles, setRoles] = useState<Role[]>([]);
  const [permissions, setPermissions] = useState<Permission[]>([]);
  const [section, setSection] = useState<Section>("overview");
  const [products, setProducts] = useState<Product[]>([]);
  const [editingProductId, setEditingProductId] = useState("");
  const [productForm, setProductForm] = useState({ name: "", sku: "", barcode: "", description: "", price: "", currency: "GBP", taxRate: "20" });
  const [catalogueSearch, setCatalogueSearch] = useState("");
  const [barcodeEntries, setBarcodeEntries] = useState<ProductBarcode[]>([{ value: "", symbology: "EAN_13", is_primary: true }]);
  const [stockLocationId, setStockLocationId] = useState("");
  const [posLocationId, setPosLocationId] = useState("");
  const [stockCount, setStockCount] = useState<StockCount | null>(null);
  const [stockBalances, setStockBalances] = useState<StockBalance[]>([]);
  const [suppliers, setSuppliers] = useState<Supplier[]>([]);
  const [purchaseOrders, setPurchaseOrders] = useState<PurchaseOrder[]>([]);
  const [supplierForm, setSupplierForm] = useState({ name: "", contact_name: "", email: "", phone: "", website: "", notes: "" });
  const [purchaseForm, setPurchaseForm] = useState({ supplier_id: "", location_id: "", expected_delivery_date: "", notes: "" });
  const [purchaseLines, setPurchaseLines] = useState<Array<{ product_id: string; quantity: string; unit_cost: string }>>([{ product_id: "", quantity: "1", unit_cost: "0.00" }]);
  const [receivingQuantities, setReceivingQuantities] = useState<Record<string, string>>({});
  const [supplierInvoices, setSupplierInvoices] = useState<SupplierInvoice[]>([]);
  const [selectedInvoice, setSelectedInvoice] = useState<SupplierInvoiceDetail | null>(null);
  const [invoicePayments, setInvoicePayments] = useState<SupplierInvoicePayment[]>([]);
  const [paymentForm, setPaymentForm] = useState({ amount: "", payment_date: new Date().toISOString().slice(0, 10), method: "bank_transfer", reference: "", notes: "" });
  const [invoiceForm, setInvoiceForm] = useState({ supplier_id: "", purchase_order_id: "", invoice_number: "", invoice_date: "", due_date: "", notes: "", supplier_gross_total: "" });
  const [invoiceLines, setInvoiceLines] = useState<Array<{ product_id: string; quantity: string; unit_cost: string; tax_rate: string; match_purchase_order: boolean }>>([{ product_id: "", quantity: "1", unit_cost: "0.00", tax_rate: "20", match_purchase_order: false }]);

  const [receiptProductId, setReceiptProductId] = useState("");
  const [receiptQuantity, setReceiptQuantity] = useState("1");
  const [receiptNote, setReceiptNote] = useState("");
  const [transferProductId, setTransferProductId] = useState("");
  const [transferDestinationId, setTransferDestinationId] = useState("");
  const [transferQuantity, setTransferQuantity] = useState("1");
  const [transferNote, setTransferNote] = useState("");
  const [heldSales, setHeldSales] = useState<HeldSale[]>([]);
  const [sumupConfig, setSumupConfig] = useState<SumUpReaderConfig>({ enabled: false, reader_id: null });
  const [sumupAttemptStatus, setSumupAttemptStatus] = useState("");
  const [sumupAttemptId, setSumupAttemptId] = useState("");
  const [sumupNeedsReconciliation, setSumupNeedsReconciliation] = useState(false);
  const [cardReceipt, setCardReceipt] = useState<CardReceipt | null>(null);
  const [heldSaleTitle, setHeldSaleTitle] = useState("");
  const [resumedHeldSaleId, setResumedHeldSaleId] = useState("");
  const [basket, setBasket] = useState<BasketLine[]>([]);
  const [productSearch, setProductSearch] = useState("");
  const [barcodeInput, setBarcodeInput] = useState("");
  const [cameraOpen, setCameraOpen] = useState(false);
  const [cameraError, setCameraError] = useState("");
  const videoRef = useRef<HTMLVideoElement>(null);
  const cameraStreamRef = useRef<MediaStream | null>(null);
  const cameraDetectorRef = useRef<CameraBarcodeDetector | null>(null);
  const cameraActiveRef = useRef(false);
  const cameraFrameRef = useRef<number | null>(null);
  const lastCameraDetectionRef = useRef(0);
  const [tendered, setTendered] = useState("");
  const [checkoutSaleId, setCheckoutSaleId] = useState("");
  const [pendingSaleLines, setPendingSaleLines] = useState<BasketLine[]>([]);
  const [receipt, setReceipt] = useState<CashReceipt | null>(null);
  const [receiptLines, setReceiptLines] = useState<BasketLine[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [token, setToken] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [businessForm, setBusinessForm] = useState({ legal_name: "", trading_name: "", company_number: "", vat_number: "", country_code: "GB", currency_code: "GBP", timezone: "Europe/London" });
  const [newBusinessName, setNewBusinessName] = useState("");
  const [locationName, setLocationName] = useState("");
  const [locationCode, setLocationCode] = useState("");
  const [locationAddress, setLocationAddress] = useState("{}");
  const [inviteEmail, setInviteEmail] = useState("");
  const [roleKey, setRoleKey] = useState("");
  const [roleName, setRoleName] = useState("");
  const [rolePermissions, setRolePermissions] = useState<string[]>([]);

  const selectedBusiness = useMemo(() => businesses.find((business) => business.id === businessId) ?? null, [businesses, businessId]);

  useEffect(() => {
    if (selectedBusiness) setBusinessForm({
      legal_name: selectedBusiness.legal_name,
      trading_name: selectedBusiness.trading_name ?? "",
      company_number: selectedBusiness.company_number ?? "",
      vat_number: selectedBusiness.vat_number ?? "",
      country_code: selectedBusiness.country_code,
      currency_code: selectedBusiness.currency_code,
      timezone: selectedBusiness.timezone,
    });
  }, [selectedBusiness]);

  const loadSession = useCallback(async () => {
    try {
      const current = await api<User>("auth/me");
      setUser(current);
      const result = await api<{ tenants: Tenant[] }>("auth/tenants");
      setTenants(result.tenants);
      setTenantId((old) => result.tenants.some((item) => item.tenant_id === old) ? old : (result.tenants[0]?.tenant_id ?? ""));
    } catch (reason) {
      setUser(null);
      setTenants([]);
      setTenantId("");
      if (!(reason instanceof ApiError && reason.status === 401)) setError(errorText(reason));
    } finally { setLoading(false); }
  }, []);

  useEffect(() => { void loadSession(); }, [loadSession]);

  const loadBusinesses = useCallback(async () => {
    if (!tenantId) return;
    setBusy(true); setError("");
    try {
      await api("tenant/context", { tenantId });
      const result = await api<{ businesses: Business[] }>("businesses", { tenantId });
      setBusinesses(result.businesses);
      setBusinessId((old) => result.businesses.some((item) => item.id === old) ? old : (result.businesses[0]?.id ?? ""));
    } catch (reason) { setError(errorText(reason)); setBusinesses([]); setBusinessId(""); }
    finally { setBusy(false); }
  }, [tenantId]);

  useEffect(() => { if (user && tenantId) void loadBusinesses(); }, [user, tenantId, loadBusinesses]);

  const loadLocations = useCallback(async () => {
    if (!tenantId || !businessId) { setLocations([]); return; }
    try {
      const result = await api<{ locations: Location[] }>("businesses/" + businessId + "/locations", { tenantId });
      setLocations(result.locations);
    } catch (reason) { setError(errorText(reason)); }
  }, [tenantId, businessId]);

  useEffect(() => { void loadLocations(); }, [loadLocations]);

  useEffect(() => {
    setPosLocationId((current) => locations.some((location) => location.id === current && location.is_active)
      ? current
      : (locations.find((location) => location.is_active)?.id ?? ""));
  }, [locations]);

  const loadStaff = useCallback(async () => {
    if (!tenantId) return;
    const results = await Promise.allSettled([
      api<{ members: Member[] }>("staff/memberships", { tenantId }),
      api<{ invitations: Invitation[] }>("staff/invitations", { tenantId }),
      api<{ roles: Role[] }>("staff/roles", { tenantId }),
      api<{ permissions: Permission[] }>("staff/permissions", { tenantId }),
    ]);
    if (results[0].status === "fulfilled") setMembers(results[0].value.members);
    if (results[1].status === "fulfilled") setInvitations(results[1].value.invitations);
    if (results[2].status === "fulfilled") setRoles(results[2].value.roles);
    if (results[3].status === "fulfilled") setPermissions(results[3].value.permissions);
    const failed = results.find((item) => item.status === "rejected");
    if (failed?.status === "rejected") setError(errorText(failed.reason));
  }, [tenantId]);

  useEffect(() => { if (section === "staff" || section === "roles") void loadStaff(); }, [section, loadStaff]);

  const loadProducts = useCallback(async () => {
    if (!tenantId) return;
    try {
      const result = await api<Product[]>("products", { tenantId });
      setProducts(result);
    } catch (reason) { setError(errorText(reason)); }
  }, [tenantId]);


  const loadPurchasing = useCallback(async () => {
    if (!tenantId) return;
    try {
      const [supplierRows, orderRows] = await Promise.all([
        api<Supplier[]>("suppliers", { tenantId }),
        api<PurchaseOrder[]>("purchase-orders", { tenantId }),
      ]);
      setSuppliers(supplierRows);
      setPurchaseOrders(orderRows);
      setPurchaseForm((old) => ({
        ...old,
        supplier_id: supplierRows.some((item) => item.id === old.supplier_id && item.is_active)
          ? old.supplier_id : (supplierRows.find((item) => item.is_active)?.id ?? ""),
        location_id: locations.some((item) => item.id === old.location_id && item.is_active)
          ? old.location_id : (locations.find((item) => item.is_active)?.id ?? ""),
      }));
    } catch (reason) { setError(errorText(reason)); }
  }, [tenantId, locations]);

  async function viewSupplierInvoice(invoiceId: string) {
    setBusy(true); setError("");
    try {
      const [detail, payments] = await Promise.all([
        api<SupplierInvoiceDetail>("supplier-invoices/" + invoiceId, { tenantId }),
        api<SupplierInvoicePayment[]>("supplier-invoices/" + invoiceId + "/payments", { tenantId }),
      ]);
      setSelectedInvoice(detail);
      setInvoicePayments(payments);
      setPaymentForm((old) => ({ ...old, amount: "", payment_date: new Date().toISOString().slice(0, 10), reference: "", notes: "" }));
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function recordSupplierPayment(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!selectedInvoice || busy) return;
    const amount = Number(paymentForm.amount);
    if (!Number.isFinite(amount) || amount <= 0 || !Number.isSafeInteger(Math.round(amount * 100))) {
      setError("Enter a valid payment amount.");
      return;
    }
    const amountMinor = Math.round(amount * 100);
    if (amountMinor > selectedInvoice.outstanding_minor) {
      setError("The payment cannot exceed the outstanding invoice balance.");
      return;
    }
    setBusy(true); setError(""); setNotice("");
    try {
      await api("supplier-invoices/" + selectedInvoice.id + "/payments", {
        method: "POST", tenantId,
        body: {
          amount_minor: amountMinor,
          payment_date: paymentForm.payment_date,
          method: paymentForm.method,
          reference: paymentForm.reference.trim() || undefined,
          notes: paymentForm.notes.trim() || undefined,
        },
      });
      const invoiceId = selectedInvoice.id;
      await loadSupplierInvoices();
      const [detail, payments] = await Promise.all([
        api<SupplierInvoiceDetail>("supplier-invoices/" + invoiceId, { tenantId }),
        api<SupplierInvoicePayment[]>("supplier-invoices/" + invoiceId + "/payments", { tenantId }),
      ]);
      setSelectedInvoice(detail);
      setInvoicePayments(payments);
      setPaymentForm((old) => ({ ...old, amount: "", reference: "", notes: "" }));
      setNotice(detail.payment_status === "paid" ? "Invoice fully paid. Payment recorded in the audit trail." : "Supplier payment recorded. Outstanding balance updated.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  const loadSupplierInvoices = useCallback(async () => {
    if (!tenantId) return;
    try {
      setSupplierInvoices(await api<SupplierInvoice[]>("supplier-invoices", { tenantId }));
    } catch (reason) { setError(errorText(reason)); }
  }, [tenantId]);

  const loadStockBalances = useCallback(async () => {
    if (!tenantId || !stockLocationId) { setStockBalances([]); return; }
    try {
      const result = await api<StockBalance[]>("stock/balances?location_id=" + encodeURIComponent(stockLocationId), { tenantId });
      setStockBalances(result);
    } catch (reason) { setError(errorText(reason)); }
  }, [tenantId, stockLocationId]);

  const loadSumUpConfig = useCallback(async () => {
    if (!tenantId) return;
    try { setSumupConfig(await api<SumUpReaderConfig>("payments/sumup/config", { tenantId })); }
    catch { setSumupConfig({ enabled: false, reader_id: null }); }
  }, [tenantId]);

  const loadHeldSales = useCallback(async () => {
    if (!tenantId) return;
    try {
      const result = await api<HeldSale[]>("held-sales", { tenantId });
      setHeldSales(result);
    } catch (reason) { setError(errorText(reason)); }
  }, [tenantId]);

  const loadActiveCheckout = useCallback(async () => {
    if (!tenantId || basket.length || checkoutSaleId) return;
    try {
      const active = await api<ActiveCheckout | null>("sales/active-checkout", { tenantId });
      if (!active || !active.lines.length) return;
      const snapshots: BasketLine[] = active.lines.map((line) => ({
        product: {
          id: line.product_id,
          name: line.name,
          sku: line.sku,
          unit_price_minor: line.unit_price_minor,
          currency: active.currency,
          tax_rate_bps: line.tax_rate_bps,
          is_active: true,
        },
        quantity: line.quantity,
      }));
      setBasket(snapshots);
      setPendingSaleLines(snapshots);
      setCheckoutSaleId(active.sale_id);
      if (active.location_id) setPosLocationId(active.location_id);
      setSumupAttemptId(active.payment_attempt?.id ?? "");
      setSumupAttemptStatus(active.payment_attempt?.status ?? "");
      setSumupNeedsReconciliation(active.payment_attempt?.status === "successful");
      setTendered("");
      setNotice(active.payment_attempt?.status === "pending"
        ? "Recovered an unpaid checkout with a card payment still awaiting confirmation. Check its status before taking another payment."
        : active.payment_attempt?.status === "successful"
          ? "Recovered a checkout with a provider success that is not yet reconciled to the sale. Do not collect another payment."
          : active.payment_attempt?.status === "failed"
            ? "Recovered an unpaid checkout. Its previous card attempt failed; you can choose another payment method."
            : "Recovered your unfinished checkout after the page was refreshed.");
    } catch (reason) {
      setError(errorText(reason));
    }
  }, [tenantId, basket.length, checkoutSaleId]);

  useEffect(() => { if (section === "pos" || section === "catalogue" || section === "inventory") void loadProducts(); if (section === "pos") { void loadHeldSales(); void loadSumUpConfig(); void loadActiveCheckout(); } }, [section, loadProducts, loadHeldSales, loadSumUpConfig, loadActiveCheckout]);
  useEffect(() => { if (section === "inventory" && stockLocationId) void loadStockBalances(); }, [section, stockLocationId, loadStockBalances]);
  useEffect(() => { if (section === "purchasing") { void loadProducts(); void loadPurchasing(); } if (section === "invoices") { void loadProducts(); void loadPurchasing(); void loadSupplierInvoices(); } }, [section, loadProducts, loadPurchasing, loadSupplierInvoices]);

  const basketTotal = basket.reduce((sum, line) => sum + line.product.unit_price_minor * line.quantity, 0);
  const basketCurrency = basket[0]?.product.currency ?? selectedBusiness?.currency_code ?? "GBP";
  const formatMoney = (minor: number, currency = basketCurrency) => new Intl.NumberFormat("en-GB", { style: "currency", currency }).format(minor / 100);

  function addToBasket(product: Product): boolean {
    if (checkoutSaleId) return false;
    if (basket.length && basket[0].product.currency !== product.currency) {
      setError("A basket cannot contain products in different currencies.");
      return false;
    }
    setBasket((old) => {
      const found = old.find((line) => line.product.id === product.id);
      return found
        ? old.map((line) => line.product.id === product.id ? { ...line, quantity: line.quantity + 1 } : line)
        : [...old, { product, quantity: 1 }];
    });
    setError("");
    setReceipt(null);
    return true;
  }

  function stopCameraScan() {
    cameraActiveRef.current = false;
    if (cameraFrameRef.current !== null) {
      cancelAnimationFrame(cameraFrameRef.current);
      cameraFrameRef.current = null;
    }
    cameraDetectorRef.current = null;
    cameraStreamRef.current?.getTracks().forEach((track) => track.stop());
    cameraStreamRef.current = null;
    if (videoRef.current) videoRef.current.srcObject = null;
    setCameraOpen(false);
  }

  useEffect(() => {
    if (section !== "pos" || checkoutSaleId) stopCameraScan();
  }, [section, checkoutSaleId]);

  async function startCameraScan() {
    setCameraError("");
    if (!navigator.mediaDevices?.getUserMedia) {
      setCameraError("Camera access is unavailable. Use HTTPS (or localhost) and check your browser permissions.");
      return;
    }
    const Detector = window.BarcodeDetector;
    if (!Detector) {
      setCameraError("This browser does not support native barcode scanning. Try a current version of Chrome or Edge, or use a USB/Bluetooth scanner.");
      return;
    }

    try {
      const supported = await Detector.getSupportedFormats();
      const formats = ["ean_13", "ean_8", "upc_a", "upc_e", "code_128", "code_39", "qr_code"].filter((format) => supported.includes(format));
      if (!formats.length) {
        setCameraError("This browser cannot scan the supported product barcode formats. Use a USB/Bluetooth scanner instead.");
        return;
      }
      const detector = new Detector({ formats });
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: false,
        video: { facingMode: { ideal: "environment" } },
      });
      cameraStreamRef.current = stream;
      const video = videoRef.current;
      if (!video) throw new Error("The camera preview is not available.");
      video.srcObject = stream;
      await video.play();
      cameraDetectorRef.current = detector;
      cameraActiveRef.current = true;
      lastCameraDetectionRef.current = 0;
      setCameraOpen(true);

      const scanFrame = async () => {
        if (!cameraActiveRef.current || !videoRef.current || !cameraDetectorRef.current) return;
        try {
          if (videoRef.current.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA && performance.now() - lastCameraDetectionRef.current >= 250) {
            lastCameraDetectionRef.current = performance.now();
            const detected = await cameraDetectorRef.current.detect(videoRef.current);
            const value = detected.find((item) => item.rawValue.trim())?.rawValue;
            if (value) {
              stopCameraScan();
              void scanBarcode(value);
              return;
            }
          }
        } catch {
          // Keep the preview running; a transient frame decode error should not stop scanning.
        }
        if (cameraActiveRef.current) {
          cameraFrameRef.current = requestAnimationFrame(() => void scanFrame());
        }
      };
      cameraFrameRef.current = requestAnimationFrame(() => void scanFrame());
    } catch (reason) {
      stopCameraScan();
      setCameraError(errorText(reason));
    }
  }

  useEffect(() => () => {
    cameraActiveRef.current = false;
    if (cameraFrameRef.current !== null) cancelAnimationFrame(cameraFrameRef.current);
    cameraStreamRef.current?.getTracks().forEach((track) => track.stop());
  }, []);

  async function scanBarcode(rawBarcode: string) {
    const barcode = rawBarcode.trim();
    if (!barcode || !tenantId || checkoutSaleId) return;
    setBarcodeInput("");
    try {
      // Ask the tenant-scoped API for an exact barcode match so scanning is
      // not limited to the first page of products loaded into the till.
      const matches = await api<Product[]>("products?q=" + encodeURIComponent(barcode), { tenantId });
      const product = matches.find((item) => item.barcode?.trim() === barcode || item.barcodes?.some((entry) => entry.value.trim() === barcode));
      if (!product) {
        setProductSearch(barcode);
        setError("No product matches barcode " + barcode + ". Check the barcode or add it to the product catalogue.");
        return;
      }
      if (!addToBasket(product)) return;
      setProductSearch("");
      setNotice(product.name + " added to the basket.");
    } catch (reason) {
      setError(errorText(reason));
    }
  }

  function setBasketQuantity(productId: string, quantity: number) {
    if (checkoutSaleId) return;
    setBasket((old) => quantity <= 0 ? old.filter((line) => line.product.id !== productId) : old.map((line) => line.product.id === productId ? { ...line, quantity: Math.min(10000, quantity) } : line));
  }

  async function saveHeldSale() {
    if (!tenantId || !basket.length || checkoutSaleId || busy) return;
    setBusy(true); setError("");
    try {
      await api<HeldSale>(resumedHeldSaleId ? "held-sales/" + resumedHeldSaleId : "held-sales", {
        method: resumedHeldSaleId ? "PUT" : "POST", tenantId,
        body: { title: heldSaleTitle.trim(), lines: basket.map((line) => ({ product_id: line.product.id, quantity: line.quantity })) },
      });
      setBasket([]); setTendered(""); setHeldSaleTitle(""); setResumedHeldSaleId("");
      await loadHeldSales();
      setNotice("Basket saved. It is held separately from completed sales.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  function resumeHeldSale(held: HeldSale) {
    if (basket.length || checkoutSaleId) {
      setError("Clear or complete the current basket before resuming a held sale.");
      return;
    }
    setResumedHeldSaleId(held.id);
    setBasket(held.lines.map((line) => ({
      product: {
        id: line.product_id, name: line.name, sku: line.sku,
        unit_price_minor: line.unit_price_minor, currency: held.currency,
        tax_rate_bps: line.tax_rate_bps, is_active: true,
      },
      quantity: line.quantity,
    })));
    setHeldSaleTitle(held.title);
    setTendered("");
    setReceipt(null);
    setNotice("Held basket resumed. Review the items and take payment when ready.");
  }

  async function deleteHeldSale(id: string) {
    if (!window.confirm("Delete this held basket? This does not affect completed sales.")) return;
    setBusy(true);
    try {
      await api("held-sales/" + id, { method: "DELETE", tenantId });
      await loadHeldSales();
      setNotice("Held basket deleted.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function startSumUpPayment() {
    if (!tenantId || !basket.length || !posLocationId || !sumupConfig.enabled || !sumupConfig.reader_id || busy) return;
    if (sumupAttemptStatus === "pending" || sumupAttemptStatus === "pending_reconciliation") {
      setError("A SumUp checkout is already awaiting a result. Check its status before trying another payment.");
      return;
    }
    setBusy(true); setError(""); setNotice(""); setSumupNeedsReconciliation(false);
    try {
      let saleId = checkoutSaleId;
      if (!saleId) {
        const sale = await api<{ id: string; amount_minor: number; currency: string; lines: Array<{ product_id: string; name: string; sku: string | null; quantity: number; unit_price_minor: number; tax_rate_bps: number }> }>("sales/basket", {
          method: "POST", tenantId,
          body: { location_id: posLocationId, lines: basket.map((line) => ({ product_id: line.product.id, quantity: line.quantity })) },
        });
        saleId = sale.id;
        const snapshots = sale.lines.map((line) => ({ product: { id: line.product_id, name: line.name, sku: line.sku, unit_price_minor: line.unit_price_minor, currency: sale.currency, tax_rate_bps: line.tax_rate_bps, is_active: true }, quantity: line.quantity }));
        setPendingSaleLines(snapshots);
        setCheckoutSaleId(saleId);
      }
      const started = await api<{ sale_id: string; payment_attempt_id: string; status: string; provider_message: string }>("sales/" + saleId + "/payments/sumup", {
        method: "POST", tenantId, body: { reader_id: sumupConfig.reader_id },
      });
      setSumupAttemptId(started.payment_attempt_id);
      setSumupAttemptStatus(started.status);
      setNotice(started.provider_message);
    } catch (reason) {
      setError(errorText(reason));
    } finally { setBusy(false); }
  }

  async function checkSumUpPayment() {
    if (!tenantId || !checkoutSaleId || busy) return;
    setBusy(true); setError("");
    try {
      const status = await api<SumUpPaymentStatus>("sales/" + checkoutSaleId + "/payments/sumup/status", { tenantId });
      setSumupAttemptId(status.payment_attempt_id);
      setSumupAttemptStatus(status.payment_status);
      if (status.payment_status === "successful" && status.sale_status === "paid") {
        const lines = pendingSaleLines.length ? pendingSaleLines : basket;
        setReceiptLines(lines);
        setCardReceipt({ sale_id: status.sale_id, payment_attempt_id: status.payment_attempt_id, amount_minor: status.amount_minor, currency: status.currency });
        if (resumedHeldSaleId) {
          try { await api("held-sales/" + resumedHeldSaleId, { method: "DELETE", tenantId }); await loadHeldSales(); }
          catch { setNotice("Card payment confirmed. The held basket could not be removed automatically; delete it from Saved for later."); }
        }
        setBasket([]); setPendingSaleLines([]); setCheckoutSaleId(""); setResumedHeldSaleId("");
        setTendered(""); setSumupAttemptStatus(""); setSumupAttemptId(""); setSumupNeedsReconciliation(false);
        setNotice("SumUp card payment confirmed by the provider. Sale is paid.");
      } else if (status.payment_status === "failed") {
        setSumupNeedsReconciliation(false);
        setNotice("SumUp reports that this card attempt failed. The sale remains unpaid; you can retry or take cash.");
      } else if (status.payment_status === "successful" && status.sale_status !== "paid") {
        setSumupNeedsReconciliation(true);
        setNotice("SumUp reports success, but the sale is not marked paid. Stop checkout and reconcile this payment before retrying.");
      } else {
        setNotice("Card payment is still awaiting the final SumUp result. Do not start another payment.");
      }
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function collectCash() {
    if (!tenantId || !basket.length || !posLocationId || busy) return;
    const tenderedMinor = Math.round(Number(tendered) * 100);
    if (!Number.isSafeInteger(tenderedMinor) || tenderedMinor <= 0) {
      setError("Enter a valid cash amount received.");
      return;
    }
    setBusy(true); setError(""); setNotice("");
    try {
      let saleId = checkoutSaleId;
      let saleLinesForReceipt = pendingSaleLines.length ? pendingSaleLines : basket;
      if (!saleId) {
        const sale = await api<{ id: string; amount_minor: number; currency: string; lines: Array<{ product_id: string; name: string; sku: string | null; quantity: number; unit_price_minor: number; tax_rate_bps: number }> }>("sales/basket", {
          method: "POST", tenantId,
          body: { location_id: posLocationId, lines: basket.map((line) => ({ product_id: line.product.id, quantity: line.quantity })) },
        });
        saleId = sale.id;
        const snapshots = sale.lines.map((line) => ({ product: { id: line.product_id, name: line.name, sku: line.sku, unit_price_minor: line.unit_price_minor, currency: sale.currency, tax_rate_bps: line.tax_rate_bps, is_active: true }, quantity: line.quantity }));
        setPendingSaleLines(snapshots);
        saleLinesForReceipt = snapshots;
        setCheckoutSaleId(saleId);
      }
      const paid = await api<CashReceipt>("sales/" + saleId + "/payments/cash", {
        method: "POST", tenantId, body: { tendered_minor: tenderedMinor },
      });
      setReceipt(paid);
      setReceiptLines(saleLinesForReceipt);
      if (resumedHeldSaleId) {
        try {
          await api("held-sales/" + resumedHeldSaleId, { method: "DELETE", tenantId });
          await loadHeldSales();
        } catch {
          setNotice("Payment recorded. The held basket could not be removed automatically; delete it from Saved for later.");
        }
      }
      setResumedHeldSaleId("");
      setBasket([]);
      setPendingSaleLines([]);
      setTendered("");
      setCheckoutSaleId("");
      setNotice("Cash payment recorded. Change due: " + formatMoney(paid.change_minor, paid.currency));
    } catch (reason) {
      if (reason instanceof ApiError && reason.status === 400) setError("Cash received is below the server-calculated total, or the amount is invalid. Adjust the tender and retry.");
      else setError(errorText(reason));
    } finally { setBusy(false); }
  }

  function cancelBasket() {
    if (checkoutSaleId) {
      setError("This basket already has an unpaid sale record. Complete its payment before starting another basket.");
      return;
    }
    setBasket([]);
    setTendered("");
    setResumedHeldSaleId("");
  }

  async function login(event: FormEvent<HTMLFormElement>) {
    event.preventDefault(); setBusy(true); setError("");
    try { await api("auth/login", { method: "POST", body: { email, password } }); setPassword(""); await loadSession(); }
    catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function logout() {
    setBusy(true);
    try { await api("auth/logout", { method: "POST" }); } catch { /* Clear local state if the session already expired. */ }
    setUser(null); setTenants([]); setTenantId(""); setBusinesses([]); setBusinessId(""); setBusy(false);
  }

  async function saveProduct(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const price = Number(productForm.price);
    const taxRate = Number(productForm.taxRate);
    if (!Number.isFinite(price) || price < 0 || !Number.isFinite(taxRate) || taxRate < 0 || taxRate > 100) {
      setError("Enter a valid non-negative price and VAT rate between 0 and 100%.");
      return;
    }
    setBusy(true); setError("");
    try {
      const body = {
        name: productForm.name.trim(),
        sku: productForm.sku.trim() || null,
        barcode: barcodeEntries.find((entry) => entry.is_primary && entry.value.trim())?.value.trim() || null,
        barcodes: barcodeEntries.filter((entry) => entry.value.trim()).map((entry) => ({ ...entry, value: entry.value.trim() })),
        description: productForm.description.trim() || null,
        unit_price_minor: Math.round(price * 100),
        currency: productForm.currency.toUpperCase(),
        tax_rate_bps: Math.round(taxRate * 100),
      };
      await api<Product>(editingProductId ? "products/" + editingProductId : "products", {
        method: editingProductId ? "PUT" : "POST", tenantId, body,
      });
      const wasEditing = Boolean(editingProductId);
      setEditingProductId("");
      setProductForm({ name: "", sku: "", barcode: "", description: "", price: "", currency: selectedBusiness?.currency_code ?? "GBP", taxRate: "20" });
      setBarcodeEntries([{ value: "", symbology: "EAN_13", is_primary: true }]);
      await loadProducts();
      setNotice(wasEditing ? "Product updated." : "Product created.");
    } catch (reason) { setError(reason instanceof ApiError && reason.status === 409 ? "That SKU or barcode is already assigned to another product in this workspace." : errorText(reason)); }
    finally { setBusy(false); }
  }

  function editProduct(product: Product) {
    setEditingProductId(product.id);
    setProductForm({
      name: product.name, sku: product.sku ?? "", barcode: product.barcode ?? "",
      description: product.description ?? "", price: (product.unit_price_minor / 100).toFixed(2),
      currency: product.currency, taxRate: (product.tax_rate_bps / 100).toString(),
    });
    setBarcodeEntries(product.barcodes?.length ? product.barcodes : product.barcode ? [{ value: product.barcode, symbology: "CODE_128", is_primary: true }] : [{ value: "", symbology: "EAN_13", is_primary: true }]);
    setError(""); setNotice("");
  }

  async function startStockCount() {
    if (!stockLocationId || busy) return;
    setBusy(true); setError(""); setNotice("");
    try {
      const result = await api<StockCount>("stock/counts", { method: "POST", tenantId, body: { location_id: stockLocationId } });
      setStockCount(result);
      setNotice("Stocktake started. Enter the physical quantity for every listed product.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function saveStockCount() {
    if (!stockCount || busy) return;
    if (stockCount.lines.some((line) => line.counted_quantity === null || line.counted_quantity.trim() === "")) {
      setError("Enter a counted quantity for every product before saving the stocktake.");
      return;
    }
    setBusy(true); setError("");
    try {
      const result = await api<StockCount>("stock/counts/" + stockCount.id + "/lines", {
        method: "PUT", tenantId,
        body: { lines: stockCount.lines.map((line) => ({ product_id: line.product_id, counted_quantity: line.counted_quantity })) },
      });
      setStockCount(result);
      setNotice("Stocktake counts saved.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function completeStockCount() {
    if (!stockCount || busy) return;
    if (stockCount.lines.some((line) => line.counted_quantity === null || line.counted_quantity.trim() === "")) {
      setError("Enter and save every counted quantity before completing the stocktake.");
      return;
    }
    if (!window.confirm("Complete this stocktake and post the stock variances to the immutable movement ledger?")) return;
    setBusy(true); setError("");
    try {
      await api<StockCount>("stock/counts/" + stockCount.id + "/lines", {
        method: "PUT", tenantId,
        body: { lines: stockCount.lines.map((line) => ({ product_id: line.product_id, counted_quantity: line.counted_quantity })) },
      });
      const result = await api<StockCount>("stock/counts/" + stockCount.id + "/complete", { method: "POST", tenantId });
      setStockCount(result);
      await loadStockBalances();
      setNotice("Stocktake completed. Variances have been recorded as stock movements.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }


  async function createSupplier(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || !supplierForm.name.trim()) return;
    setBusy(true); setError(""); setNotice("");
    try {
      await api<Supplier>("suppliers", {
        method: "POST", tenantId,
        body: {
          name: supplierForm.name.trim(),
          contact_name: supplierForm.contact_name.trim() || undefined,
          email: supplierForm.email.trim() || undefined,
          phone: supplierForm.phone.trim() || undefined,
          website: supplierForm.website.trim() || undefined,
          notes: supplierForm.notes.trim() || undefined,
        },
      });
      setSupplierForm({ name: "", contact_name: "", email: "", phone: "", website: "", notes: "" });
      await loadPurchasing();
      setNotice("Supplier saved.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function createPurchaseOrder(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || !purchaseForm.supplier_id || !purchaseForm.location_id || !purchaseLines.length) return;
    const productIds = purchaseLines.map((line) => line.product_id);
    if (productIds.some((id) => !id) || new Set(productIds).size !== productIds.length) {
      setError("Choose a different product for each purchase order line.");
      return;
    }
    if (purchaseLines.some((line) => !Number.isFinite(Number(line.quantity)) || Number(line.quantity) <= 0
      || !Number.isFinite(Number(line.unit_cost)) || Number(line.unit_cost) < 0)) {
      setError("Enter a valid quantity and unit cost for every order line.");
      return;
    }
    setBusy(true); setError(""); setNotice("");
    try {
      await api<PurchaseOrder>("purchase-orders", {
        method: "POST", tenantId,
        body: {
          supplier_id: purchaseForm.supplier_id,
          location_id: purchaseForm.location_id,
          currency_code: selectedBusiness?.currency_code ?? "GBP",
          expected_delivery_date: purchaseForm.expected_delivery_date || undefined,
          notes: purchaseForm.notes.trim() || undefined,
          lines: purchaseLines.map((line) => ({ product_id: line.product_id, ordered_quantity: line.quantity, unit_cost_minor: Math.round(Number(line.unit_cost) * 100) })),
        },
      });
      setPurchaseForm((old) => ({ ...old, expected_delivery_date: "", notes: "" }));
      setPurchaseLines([{ product_id: "", quantity: "1", unit_cost: "0.00" }]);
      await loadPurchasing();
      setNotice("Draft purchase order created. Issue it when you are ready to send it to the supplier.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function issuePurchaseOrder(order: PurchaseOrder) {
    if (busy || order.status !== "draft") return;
    if (!window.confirm("Issue purchase order " + order.po_number + "?")) return;
    setBusy(true); setError(""); setNotice("");
    try {
      await api<PurchaseOrder>("purchase-orders/" + order.id + "/issue", { method: "POST", tenantId });
      await loadPurchasing();
      setNotice(order.po_number + " issued.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function receivePurchaseOrder(order: PurchaseOrder) {
    if (busy || !["ordered", "partially_received"].includes(order.status)) return;
    const lines = order.lines
      .map((line) => ({ purchase_order_line_id: line.id, quantity: (receivingQuantities[line.id] ?? "").trim() }))
      .filter((line) => line.quantity && Number(line.quantity) > 0);
    if (!lines.length) { setError("Enter at least one quantity to receive."); return; }
    setBusy(true); setError(""); setNotice("");
    try {
      await api("purchase-orders/" + order.id + "/receipts", {
        method: "POST", tenantId,
        body: { lines },
      });
      setReceivingQuantities((old) => {
        const next = { ...old };
        order.lines.forEach((line) => delete next[line.id]);
        return next;
      });
      await loadPurchasing();
      setStockLocationId(order.location_id);
      const balances = await api<StockBalance[]>("stock/balances?location_id=" + encodeURIComponent(order.location_id), { tenantId });
      setStockBalances(balances);
      setNotice("Delivery recorded against " + order.po_number + ". Stock balances have been updated.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }


  async function createSupplierInvoice(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || !invoiceForm.supplier_id || !invoiceForm.invoice_number.trim() || !invoiceForm.invoice_date) return;
    if (invoiceForm.supplier_gross_total.trim() && (!Number.isFinite(Number(invoiceForm.supplier_gross_total)) || Number(invoiceForm.supplier_gross_total) < 0)) {
      setError("Enter a valid supplier-stated gross total or leave it blank.");
      return;
    }
    const productIds = invoiceLines.map((line) => line.product_id);
    if (productIds.some((id) => !id) || new Set(productIds).size !== productIds.length) {
      setError("Choose a different product for each invoice line.");
      return;
    }
    if (invoiceLines.some((line) => !Number.isFinite(Number(line.quantity)) || Number(line.quantity) <= 0
      || !Number.isFinite(Number(line.unit_cost)) || Number(line.unit_cost) < 0
      || !Number.isFinite(Number(line.tax_rate)) || Number(line.tax_rate) < 0 || Number(line.tax_rate) > 100)) {
      setError("Check each invoice line quantity, unit cost and VAT rate.");
      return;
    }
    if (invoiceLines.some((line) => line.match_purchase_order) && !invoiceForm.purchase_order_id) {
      setError("Choose a purchase order before matching invoice lines.");
      return;
    }
    setBusy(true); setError(""); setNotice("");
    try {
      await api<SupplierInvoice>("supplier-invoices", {
        method: "POST", tenantId,
        body: {
          supplier_id: invoiceForm.supplier_id,
          purchase_order_id: invoiceForm.purchase_order_id || undefined,
          invoice_number: invoiceForm.invoice_number.trim(),
          invoice_date: invoiceForm.invoice_date,
          due_date: invoiceForm.due_date || undefined,
          currency_code: selectedBusiness?.currency_code ?? "GBP",
          supplier_stated_gross_minor: invoiceForm.supplier_gross_total.trim() ? Math.round(Number(invoiceForm.supplier_gross_total) * 100) : undefined,
          notes: invoiceForm.notes.trim() || undefined,
          lines: invoiceLines.map((line) => ({
            product_id: line.product_id,
            quantity: line.quantity,
            unit_cost_minor: Math.round(Number(line.unit_cost) * 100),
            tax_rate_bps: Math.round(Number(line.tax_rate) * 100),
            match_purchase_order: line.match_purchase_order,
          })),
        },
      });
      setInvoiceForm((old) => ({ ...old, invoice_number: "", invoice_date: "", due_date: "", notes: "", supplier_gross_total: "" }));
      setInvoiceLines([{ product_id: "", quantity: "1", unit_cost: "0.00", tax_rate: "20", match_purchase_order: false }]);
      await loadSupplierInvoices();
      setNotice("Supplier invoice recorded. Review any unit-cost variances before approving it for payment.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function receiveStock() {
    if (!stockLocationId || !receiptProductId || !receiptQuantity.trim() || busy) return;
    setBusy(true); setError(""); setNotice("");
    try {
      await api("stock/receipts", {
        method: "POST", tenantId,
        body: { location_id: stockLocationId, product_id: receiptProductId, quantity: receiptQuantity, note: receiptNote.trim() || undefined },
      });
      setReceiptQuantity("1"); setReceiptNote("");
      await loadStockBalances();
      setNotice("Goods received and added to the stock movement ledger.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function transferStock() {
    if (!stockLocationId || !transferDestinationId || !transferProductId || !transferQuantity.trim() || busy) return;
    setBusy(true); setError(""); setNotice("");
    try {
      await api("stock/transfers", {
        method: "POST", tenantId,
        body: { source_location_id: stockLocationId, destination_location_id: transferDestinationId, product_id: transferProductId, quantity: transferQuantity, note: transferNote.trim() || undefined },
      });
      setTransferQuantity("1"); setTransferNote("");
      await loadStockBalances();
      setNotice("Stock transfer recorded at both locations.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  function printProductLabels(product: Product) {
    const entries = product.barcodes?.length ? product.barcodes : product.barcode ? [{ value: product.barcode, symbology: "CODE_128", is_primary: true }] : [];
    if (!entries.length) { setError("Add at least one barcode before printing labels."); return; }
    const escapeHtml = (value: string) => value.replace(/[&<>"]/g, (character) => {
      const escaped: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
      return escaped[character] ?? character;
    });
    const labels = entries.map((entry) => "<article class='label'><strong>" + escapeHtml(product.name) + "</strong><span class='code'>" + escapeHtml(entry.value) + "</span><small>" + escapeHtml(entry.symbology) + " - " + (entry.is_primary ? "Primary" : "Alternate") + "</small><small>" + escapeHtml(product.sku ?? "") + "</small></article>").join("");
    const printWindow = window.open("", "_blank");
    if (!printWindow) { setError("Allow pop-ups to print product labels."); return; }
    const html = "<!doctype html><html><head><title>Product labels</title><style>@page{size:A4;margin:10mm}*{box-sizing:border-box}body{font:12px Arial,sans-serif;margin:0}.sheet{display:grid;grid-template-columns:repeat(3,1fr);gap:3mm}.label{height:32mm;border:1px dashed #aaa;padding:3mm;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:2mm;text-align:center;overflow:hidden}.label strong{font-size:11px}.code{font-family:monospace;font-size:15px;font-weight:bold;letter-spacing:1px;overflow-wrap:anywhere}.label small{font-size:8px;color:#444}</style></head><body><main class='sheet'>" + labels + "</main></body></html>";
    printWindow.document.write(html);
    printWindow.document.close();
    printWindow.focus();
    printWindow.print();
  }

  async function archiveProduct(product: Product) {
    if (!window.confirm("Archive " + product.name + "? It will disappear from new till sales, but existing sale records remain unchanged.")) return;
    setBusy(true); setError("");
    try {
      await api("products/" + product.id, { method: "DELETE", tenantId });
      await loadProducts();
      setNotice(product.name + " archived.");
      if (editingProductId === product.id) setEditingProductId("");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function saveBusiness(event: FormEvent<HTMLFormElement>) {
    event.preventDefault(); if (!selectedBusiness) return; setBusy(true); setError("");
    try {
      await api("businesses/" + selectedBusiness.id, { method: "PUT", tenantId, body: {
        legal_name: businessForm.legal_name || selectedBusiness.legal_name,
        trading_name: businessForm.trading_name || null,
        company_number: businessForm.company_number || null,
        vat_number: businessForm.vat_number || null,
        country_code: businessForm.country_code,
        currency_code: businessForm.currency_code,
        timezone: businessForm.timezone,
      }});
      await loadBusinesses(); setNotice("Business settings saved.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function createBusiness(event: FormEvent<HTMLFormElement>) {
    event.preventDefault(); setBusy(true); setError("");
    try {
      await api("businesses/create", { method: "POST", tenantId, body: { legal_name: newBusinessName, trading_name: null, company_number: null, vat_number: null, country_code: "GB", currency_code: "GBP", timezone: "Europe/London" } });
      setNewBusinessName(""); await loadBusinesses(); setNotice("Business created.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function createLocation(event: FormEvent<HTMLFormElement>) {
    event.preventDefault(); if (!businessId) return; setBusy(true); setError("");
    try {
      const address = JSON.parse(locationAddress) as Record<string, unknown>;
      await api("businesses/" + businessId + "/locations/create", { method: "POST", tenantId, body: { name: locationName, location_code: locationCode || null, address } });
      setLocationName(""); setLocationCode(""); setLocationAddress("{}"); await loadLocations(); setNotice("Location created.");
    } catch (reason) { setError(reason instanceof SyntaxError ? "Address must be valid JSON." : errorText(reason)); }
    finally { setBusy(false); }
  }

  async function changeLocation(location: Location) {
    setBusy(true); setError("");
    try {
      await api("business-locations/" + location.id, { method: "PUT", tenantId, body: { name: location.name, location_code: location.location_code, address: location.address, is_active: !location.is_active } });
      await loadLocations(); setNotice(location.is_active ? "Location deactivated." : "Location reactivated.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function invite(event: FormEvent<HTMLFormElement>) {
    event.preventDefault(); setBusy(true); setError(""); setToken("");
    try {
      const result = await api<{ token: string }>("staff/invitations", { method: "POST", tenantId, body: { email: inviteEmail } });
      setToken(result.token); setInviteEmail(""); await loadStaff(); setNotice("Invitation created. Deliver its token securely; email delivery is not configured.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function revokeInvitation(id: string) {
    setBusy(true);
    try { await api("staff/invitations/" + id, { method: "DELETE", tenantId }); await loadStaff(); setNotice("Invitation revoked."); }
    catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function removeMember(id: string) {
    if (!window.confirm("Remove this person's membership from the selected tenant?")) return;
    setBusy(true);
    try { await api("staff/memberships/" + id, { method: "DELETE", tenantId }); await loadStaff(); setNotice("Membership removed."); }
    catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  async function createRole(event: FormEvent<HTMLFormElement>) {
    event.preventDefault(); setBusy(true);
    try {
      await api("staff/roles", { method: "POST", tenantId, body: { role_key: roleKey, display_name: roleName, permission_keys: rolePermissions } });
      setRoleKey(""); setRoleName(""); setRolePermissions([]); await loadStaff(); setNotice("Custom role created.");
    } catch (reason) { setError(errorText(reason)); }
    finally { setBusy(false); }
  }

  if (loading) return <main className="center"><div className="spinner" /><p>Loading TomOS POS…</p></main>;

  if (!user) return <main className="login-wrap"><section className="login-card">
    <div className="mark">T</div><p className="eyebrow">BUSINESS MANAGEMENT</p><h1>Welcome to TomOS POS</h1>
    <p className="muted">Sign in to manage your business, locations and team.</p>
    {error && <p className="alert error">{error}</p>}
    <form onSubmit={login} className="stack">
      <Input label="Email address" value={email} onChange={setEmail} required type="email" />
      <Input label="Password" value={password} onChange={setPassword} required type="password" />
      <button className="primary full" disabled={busy}>{busy ? "Signing in…" : "Sign in"}</button>
    </form>
    <p className="fine">Accounts are created by a workspace administrator.</p>
  </section></main>;

  const nav: { id: Section; label: string }[] = [
    { id: "overview", label: "Overview" }, { id: "pos", label: "Till / checkout" }, { id: "catalogue", label: "Product catalogue" }, { id: "inventory", label: "Stocktaking" }, { id: "purchasing", label: "Suppliers & purchasing" }, { id: "invoices", label: "Supplier invoices" }, { id: "business", label: "Business & locations" },
    { id: "staff", label: "Staff" }, { id: "roles", label: "Roles & permissions" },
  ];

  return <main className="shell">
    <aside className="sidebar">
      <div className="brand"><span className="mark small">T</span><span><b>TomOS</b><small>POINT OF SALE</small></span></div>
      <p className="side-label">WORKSPACE</p>
      {nav.map((item) => <button key={item.id} className={"nav-item " + (section === item.id ? "active" : "")} onClick={() => { setSection(item.id); setError(""); setNotice(""); }}><i />{item.label}</button>)}
      <div className="side-foot">● &nbsp; Self-hosted workspace</div>
    </aside>
    <section className="main">
      <header className="topbar">
        <div><p className="eyebrow">TOMOS POS / MANAGEMENT</p><h2>{nav.find((item) => item.id === section)?.label}</h2></div>
        <div className="actions">
          <select aria-label="Select workspace" value={tenantId} onChange={(event) => setTenantId(event.target.value)}>{tenants.map((tenant) => <option key={tenant.tenant_id} value={tenant.tenant_id}>{tenant.display_name}</option>)}</select>
          <span className="user-chip">{user.display_name}</span><button className="quiet" onClick={logout} disabled={busy}>Sign out</button>
        </div>
      </header>
      {error && <p className="alert error">{error}</p>}{notice && <p className="alert success">{notice}</p>}
      {!tenants.length ? <section className="panel"><h3>No active workspace</h3><p className="muted">Your account has no active tenant membership. Ask an administrator for an invitation.</p></section> : <>
        {section === "overview" && <div className="stack">
          <section className="welcome"><p className="eyebrow">YOUR WORKSPACE</p><h1>Good to see you, {user.display_name.split(" ")[0]}.</h1><p>Manage business details, locations and team access from one place.</p></section>
          <div className="stats">
            <article className="stat"><span>Businesses</span><b>{businesses.length}</b><small>In this workspace</small></article>
            <article className="stat"><span>Locations</span><b>{locations.length}</b><small>For the selected business</small></article>
            <article className="stat"><span>Team members</span><b>{members.length || "—"}</b><small>Staff list loads when opened</small></article>
          </div>
          <section className="panel"><p className="eyebrow">SELECTED BUSINESS</p><h3>{selectedBusiness?.trading_name || selectedBusiness?.legal_name || "No business selected"}</h3><p className="muted">{selectedBusiness ? selectedBusiness.country_code + " · " + selectedBusiness.currency_code + " · " + selectedBusiness.timezone : "Create a business to get started."}</p><button className="secondary" onClick={() => setSection("business")}>Manage business</button></section>
        </div>}

        {section === "pos" && <div className="pos-layout">
          <section className="panel">
            <div className="pos-heading"><div><p className="eyebrow">HELD BASKETS</p><h3>Saved for later</h3></div><button className="quiet" onClick={() => void loadHeldSales()} disabled={busy}>Refresh</button></div>
            {heldSales.length === 0 ? <p className="muted">No held baskets yet. Save an unfinished basket to resume it later.</p> : heldSales.map((held) =>
              <div className="list-row" key={held.id}>
                <span><b>{held.title || "Untitled held sale"}</b><small>{held.line_count} lines · {new Date(held.updated_at).toLocaleString("en-GB")} · {formatMoney(held.amount_minor, held.currency)}</small></span>
                <span className="actions"><button className="secondary" onClick={() => resumeHeldSale(held)} disabled={busy || !!basket.length || !!checkoutSaleId}>Resume</button><button className="quiet danger" onClick={() => void deleteHeldSale(held.id)} disabled={busy}>Delete</button></span>
              </div>
            )}
          </section>
          <section className="panel">
            <div className="pos-heading"><div><p className="eyebrow">PRODUCT CATALOGUE</p><h3>Choose items</h3></div><button className="quiet" onClick={() => void loadProducts()} disabled={busy}>Refresh</button></div>
            <label className="field"><span>Scan barcode (USB / Bluetooth scanner)</span><input value={barcodeInput} onChange={(event) => setBarcodeInput(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void scanBarcode(barcodeInput); } }} placeholder="Scan a barcode and press Enter" autoComplete="off" disabled={!!checkoutSaleId || cameraOpen} /></label>
            <p className="fine">USB and Bluetooth scanners work in keyboard mode. Configure the scanner to send Enter after each scan.</p>
            <div className="cash-shortcuts">
              <button className="secondary" type="button" onClick={() => void startCameraScan()} disabled={!!checkoutSaleId || cameraOpen}>Use camera to scan</button>
              {cameraOpen && <button className="quiet" type="button" onClick={stopCameraScan}>Stop camera</button>}
            </div>
            <div className="camera-preview" style={{ marginTop: cameraOpen ? 12 : 0 }}>
              <video ref={videoRef} autoPlay muted playsInline aria-label="Live barcode scanner camera preview" style={{ position: cameraOpen ? "static" : "absolute", width: cameraOpen ? "100%" : 1, height: cameraOpen ? "auto" : 1, maxHeight: 360, opacity: cameraOpen ? 1 : 0, pointerEvents: cameraOpen ? "auto" : "none", background: "#000", borderRadius: 10 }} />
              {cameraOpen && <p className="fine">Point the camera at a product barcode. Scanning stops after the first detected code.</p>}
            </div>
            {cameraError && <p className="alert error" role="alert">{cameraError}</p>}
            <Input label="Search products" value={productSearch} onChange={setProductSearch} />
            <div className="product-grid">
              {products.filter((product) => (product.name + " " + (product.sku ?? "") + " " + (product.barcode ?? "") + " " + (product.barcodes ?? []).map((entry) => entry.value).join(" ")).toLowerCase().includes(productSearch.toLowerCase())).map((product) =>
                <button className="product-tile" key={product.id} onClick={() => addToBasket(product)} disabled={busy || !!checkoutSaleId}>
                  <b>{product.name}</b><small>{product.sku || "No SKU"}{product.barcode ? " · " + product.barcode : ""} · {product.tax_rate_bps / 100}% VAT</small><strong>{formatMoney(product.unit_price_minor, product.currency)}</strong>
                </button>
              )}
            </div>
            {!products.length && <p className="muted">No active products found. Add products in the catalogue before taking sales.</p>}
          </section>
          <section className="panel basket-panel">
            <p className="eyebrow">CURRENT SALE</p><h3>Basket</h3>
            <label className="field"><span>Sale location (stock will be deducted here)</span><select value={posLocationId} onChange={(event) => setPosLocationId(event.target.value)} disabled={!!checkoutSaleId || busy}>
              <option value="">Choose a location</option>
              {locations.filter((location) => location.is_active).map((location) => <option key={location.id} value={location.id}>{location.name}</option>)}
            </select></label>
            {!locations.some((location) => location.is_active) && <p className="fine">Create an active business location before taking product sales.</p>}
            {basket.map((line) => <div className="basket-row" key={line.product.id}>
              <div className="basket-description"><b>{line.product.name}</b><small>{formatMoney(line.product.unit_price_minor, line.product.currency)} each</small></div>
              <div className="quantity-controls"><button aria-label={"Remove one " + line.product.name} onClick={() => setBasketQuantity(line.product.id, line.quantity - 1)} disabled={!!checkoutSaleId}>−</button><span>{line.quantity}</span><button aria-label={"Add one " + line.product.name} onClick={() => setBasketQuantity(line.product.id, line.quantity + 1)} disabled={!!checkoutSaleId}>+</button><button className="remove-line" aria-label={"Remove " + line.product.name} onClick={() => setBasketQuantity(line.product.id, 0)} disabled={!!checkoutSaleId}>×</button></div>
              <b>{formatMoney(line.product.unit_price_minor * line.quantity, line.product.currency)}</b>
            </div>)}
            {!basket.length && <p className="muted">Your basket is empty. Select products to begin.</p>}
            <div className="basket-total"><span>Total due</span><strong>{formatMoney(basketTotal, basketCurrency)}</strong></div>
            <label className="field"><span>Cash received ({basketCurrency})</span><input inputMode="decimal" type="number" min="0" step="0.01" value={tendered} onChange={(event) => setTendered(event.target.value)} placeholder="0.00" /></label>
            <div className="cash-shortcuts">{[basketTotal, 5000, 10000, 20000].filter((value, index, values) => value > 0 && values.indexOf(value) === index).map((value) => <button className="secondary" key={value} onClick={() => setTendered((value / 100).toFixed(2))}>{formatMoney(value)}</button>)}</div>
            <div className="field"><label htmlFor="held-sale-title">Held basket name (optional)</label><input id="held-sale-title" value={heldSaleTitle} onChange={(event) => setHeldSaleTitle(event.target.value)} maxLength={120} placeholder="e.g. Customer collection" disabled={!!checkoutSaleId} /></div>
            <div className="pos-actions"><button className="secondary" onClick={() => void saveHeldSale()} disabled={!basket.length || busy || !!checkoutSaleId}>Save basket for later</button><button className="quiet danger" onClick={cancelBasket} disabled={!basket.length || busy || !!checkoutSaleId}>Clear basket</button><button className="primary" onClick={() => void collectCash()} disabled={!basket.length || !posLocationId || busy || !tendered || sumupNeedsReconciliation || sumupAttemptStatus === "pending" || sumupAttemptStatus === "pending_reconciliation"}>{busy ? "Processing…" : "Take cash payment"}</button>
              <button className="secondary" onClick={() => void startSumUpPayment()} disabled={!basket.length || !posLocationId || busy || !sumupConfig.enabled || !sumupConfig.reader_id || sumupNeedsReconciliation || sumupAttemptStatus === "pending" || sumupAttemptStatus === "pending_reconciliation"}>{busy ? "Processing…" : "Take card payment (SumUp)"}</button></div>
            {!sumupConfig.enabled && <p className="fine">SumUp is not configured on the server. Cash checkout remains available.</p>}
            {checkoutSaleId && <p className="fine">An unpaid sale has been created. Retry payment here; do not create a duplicate sale.</p>}
            {(sumupAttemptStatus === "pending" || sumupAttemptStatus === "pending_reconciliation") && <div className="notice"><b>Card checkout awaiting result</b><p>{sumupAttemptStatus === "pending_reconciliation" ? "The request outcome was uncertain. Do not start another attempt until the provider state is checked." : "The reader accepted checkout. The sale remains unpaid until SumUp confirms the final result."}</p><button className="secondary" onClick={() => void checkSumUpPayment()} disabled={busy}>Check card payment status</button></div>}
            {sumupAttemptStatus === "failed" && <div className="notice"><p>SumUp reports this attempt failed. The sale is still unpaid.</p><button className="secondary" onClick={() => void startSumUpPayment()} disabled={busy || !sumupConfig.enabled}>Retry card payment</button></div>}
          </section>
          {cardReceipt && <section className="panel receipt-panel">
            <p className="eyebrow">CARD PAYMENT COMPLETE</p><h3>Receipt</h3>
            <p>Sale {cardReceipt.sale_id}</p>
            {receiptLines.map((line) => <div className="list-row" key={line.product.id}><span>{line.quantity} × {line.product.name}</span><b>{formatMoney(line.product.unit_price_minor * line.quantity, cardReceipt.currency)}</b></div>)}
            <div className="receipt-amount"><span>Total</span><b>{formatMoney(cardReceipt.amount_minor, cardReceipt.currency)}</b></div>
            <p className="fine">Payment method: SumUp Solo · Attempt: {cardReceipt.payment_attempt_id}</p>
            <button className="secondary" onClick={() => window.print()}>Print receipt</button>
          </section>}
          {receipt && <section className="panel receipt-panel">
            <p className="eyebrow">PAYMENT COMPLETE</p><h3>Receipt</h3>
            <p>Sale {receipt.sale_id}</p>
            {receiptLines.map((line) => <div className="list-row" key={line.product.id}><span>{line.quantity} × {line.product.name}</span><b>{formatMoney(line.product.unit_price_minor * line.quantity, receipt.currency)}</b></div>)}
            <div className="receipt-amount"><span>Total</span><b>{formatMoney(receipt.amount_minor, receipt.currency)}</b></div>
            <div className="list-row"><span>Cash received</span><b>{formatMoney(receipt.tendered_minor, receipt.currency)}</b></div>
            <div className="list-row"><span>Change</span><b>{formatMoney(receipt.change_minor, receipt.currency)}</b></div>
            <p className="fine">Payment ID: {receipt.payment_id}</p>
            <button className="secondary" onClick={() => window.print()}>Print receipt</button>
          </section>}
        </div>}

        {section === "catalogue" && <div className="columns">
          <section className="panel">
            <p className="eyebrow">PRODUCT MANAGEMENT</p><h3>{editingProductId ? "Edit product" : "Add a product"}</h3>
            <form className="stack" onSubmit={saveProduct}>
              <Input label="Product name" value={productForm.name} onChange={(v) => setProductForm((s) => ({ ...s, name: v }))} required />
              <Input label="SKU (optional)" value={productForm.sku} onChange={(v) => setProductForm((s) => ({ ...s, sku: v }))} />
              <div className="stack">
                <div className="pos-heading"><b>Product barcodes</b><button className="quiet" type="button" onClick={() => setBarcodeEntries((old) => [...old, { value: "", symbology: "EAN_13", is_primary: old.length === 0 }])}>Add barcode</button></div>
                {barcodeEntries.map((entry, index) => <div className="stack divider" key={index}>
                  <Input label={"Barcode " + (index + 1)} value={entry.value} onChange={(value) => setBarcodeEntries((old) => old.map((item, i) => i === index ? { ...item, value } : item))} />
                  <label className="field"><span>Barcode format</span><select value={entry.symbology} onChange={(event) => setBarcodeEntries((old) => old.map((item, i) => i === index ? { ...item, symbology: event.target.value } : item))}>
                    <option value="EAN_13">EAN-13</option><option value="EAN_8">EAN-8</option><option value="UPC_A">UPC-A</option><option value="UPC_E">UPC-E</option><option value="CODE_128">Code 128</option><option value="CODE_39">Code 39</option><option value="QR">QR</option>
                  </select></label>
                  <label className="check"><input type="radio" name="primary-barcode" checked={entry.is_primary} onChange={() => setBarcodeEntries((old) => old.map((item, i) => ({ ...item, is_primary: i === index })))} /><span>Primary barcode</span></label>
                  {barcodeEntries.length > 1 && <button className="quiet danger" type="button" onClick={() => setBarcodeEntries((old) => { const next = old.filter((_, i) => i !== index); if (!next.some((item) => item.is_primary) && next.length) next[0] = { ...next[0], is_primary: true }; return next; })}>Remove barcode</button>}
                </div>)}
              </div>
              <label className="field"><span>Description (optional)</span><textarea rows={3} value={productForm.description} onChange={(event) => setProductForm((s) => ({ ...s, description: event.target.value }))} maxLength={1000} /></label>
              <Input label="Unit price" type="number" step="0.01" min={0} value={productForm.price} onChange={(v) => setProductForm((s) => ({ ...s, price: v }))} required />
              <Input label="Currency (ISO 4217)" value={productForm.currency} onChange={(v) => setProductForm((s) => ({ ...s, currency: v.toUpperCase() }))} required />
              <Input label="VAT rate (%)" type="number" step="0.01" min={0} max={100} value={productForm.taxRate} onChange={(v) => setProductForm((s) => ({ ...s, taxRate: v }))} required />
              <div className="pos-actions"><button className="primary" disabled={busy}>{busy ? "Saving…" : editingProductId ? "Save changes" : "Create product"}</button>{editingProductId && <button className="quiet" type="button" onClick={() => { setEditingProductId(""); setProductForm({ name: "", sku: "", barcode: "", description: "", price: "", currency: selectedBusiness?.currency_code ?? "GBP", taxRate: "20" }); }}>Cancel edit</button>}</div>
            </form>
            <p className="fine">Each product can have up to 20 barcodes. EAN/UPC check digits and Code 39 character rules are checked by the API; barcodes must be unique within this workspace.</p>
          </section>
          <section className="panel">
            <div className="pos-heading"><div><p className="eyebrow">ACTIVE PRODUCTS</p><h3>Catalogue</h3></div><button className="quiet" onClick={() => void loadProducts()} disabled={busy}>Refresh</button></div>
            <Input label="Search name, SKU or barcode" value={catalogueSearch} onChange={setCatalogueSearch} />
            {products.filter((product) => (product.name + " " + (product.sku ?? "") + " " + (product.barcode ?? "")).toLowerCase().includes(catalogueSearch.toLowerCase())).map((product) =>
              <div className="list-row" key={product.id}>
                <div><b>{product.name}</b><small>{product.sku || "No SKU"} · {product.barcodes?.length ?? (product.barcode ? 1 : 0)} barcode(s) · {product.currency} {(product.unit_price_minor / 100).toFixed(2)} · VAT {product.tax_rate_bps / 100}%</small></div>
                <span className="actions"><button className="quiet" onClick={() => editProduct(product)} disabled={busy}>Edit</button><button className="quiet" onClick={() => printProductLabels(product)} disabled={busy}>Print labels</button><button className="quiet danger" onClick={() => void archiveProduct(product)} disabled={busy}>Archive</button></span>
              </div>
            )}
            {!products.length && <p className="muted">No active products yet. Add your first product using the form.</p>}
          </section>
        </div>}


        {section === "purchasing" && <div className="columns">
          <section className="panel">
            <div className="pos-heading"><div><p className="eyebrow">SUPPLIER DIRECTORY</p><h3>Suppliers</h3></div><button className="quiet" type="button" onClick={() => void loadPurchasing()} disabled={busy}>Refresh</button></div>
            <form className="stack" onSubmit={createSupplier}>
              <Input label="Supplier / company name" value={supplierForm.name} onChange={(value) => setSupplierForm((old) => ({ ...old, name: value }))} required />
              <Input label="Contact name" value={supplierForm.contact_name} onChange={(value) => setSupplierForm((old) => ({ ...old, contact_name: value }))} />
              <Input label="Email" type="email" value={supplierForm.email} onChange={(value) => setSupplierForm((old) => ({ ...old, email: value }))} />
              <Input label="Telephone" value={supplierForm.phone} onChange={(value) => setSupplierForm((old) => ({ ...old, phone: value }))} />
              <Input label="Website" value={supplierForm.website} onChange={(value) => setSupplierForm((old) => ({ ...old, website: value }))} />
              <label className="field"><span>Notes</span><textarea rows={2} maxLength={2000} value={supplierForm.notes} onChange={(event) => setSupplierForm((old) => ({ ...old, notes: event.target.value }))} /></label>
              <button className="primary" disabled={busy || !supplierForm.name.trim()}>{busy ? "Saving…" : "Add supplier"}</button>
            </form>
            <div className="divider"><h4>Saved suppliers</h4>
              {suppliers.map((supplier) => <div className="list-row" key={supplier.id}>
                <div><b>{supplier.name}</b><small>{[supplier.contact_name, supplier.email, supplier.phone].filter(Boolean).join(" · ") || "No contact details"} · {supplier.is_active ? "Active" : "Inactive"}</small></div>
              </div>)}
              {!suppliers.length && <p className="muted">No suppliers yet. Add a supplier to start creating purchase orders.</p>}
            </div>
          </section>
          <section className="panel">
            <p className="eyebrow">PURCHASE ORDER</p><h3>Create a draft order</h3>
            <p className="muted">Choose the supplier, delivery location and product. Orders do not affect stock until goods are received.</p>
            <form className="stack" onSubmit={createPurchaseOrder}>
              <label className="field"><span>Supplier</span><select value={purchaseForm.supplier_id} onChange={(event) => setPurchaseForm((old) => ({ ...old, supplier_id: event.target.value }))} required>
                <option value="">Choose supplier</option>{suppliers.filter((supplier) => supplier.is_active).map((supplier) => <option key={supplier.id} value={supplier.id}>{supplier.name}</option>)}
              </select></label>
              <label className="field"><span>Delivery location</span><select value={purchaseForm.location_id} onChange={(event) => setPurchaseForm((old) => ({ ...old, location_id: event.target.value }))} required>
                <option value="">Choose location</option>{locations.filter((location) => location.is_active).map((location) => <option key={location.id} value={location.id}>{location.name}</option>)}
              </select></label>
              <div className="stack">
                <div className="pos-heading"><b>Order lines</b><button className="quiet" type="button" onClick={() => setPurchaseLines((old) => [...old, { product_id: "", quantity: "1", unit_cost: "0.00" }])} disabled={busy || purchaseLines.length >= 500}>Add product</button></div>
                {purchaseLines.map((line, index) => <div className="stack divider" key={index}>
                  <label className="field"><span>Product {index + 1}</span><select value={line.product_id} onChange={(event) => setPurchaseLines((old) => old.map((item, i) => i === index ? { ...item, product_id: event.target.value } : item))} required>
                    <option value="">Choose product</option>{products.filter((product) => product.is_active && (!purchaseLines.some((item, i) => i !== index && item.product_id === product.id))).map((product) => <option key={product.id} value={product.id}>{product.name}{product.sku ? " · " + product.sku : ""}</option>)}
                  </select></label>
                  <Input label="Quantity ordered" type="number" min={0.001} step="0.001" value={line.quantity} onChange={(value) => setPurchaseLines((old) => old.map((item, i) => i === index ? { ...item, quantity: value } : item))} required />
                  <Input label={"Unit cost (" + (selectedBusiness?.currency_code ?? "GBP") + ")"} type="number" min={0} step="0.01" value={line.unit_cost} onChange={(value) => setPurchaseLines((old) => old.map((item, i) => i === index ? { ...item, unit_cost: value } : item))} required />
                  {purchaseLines.length > 1 && <button className="quiet danger" type="button" onClick={() => setPurchaseLines((old) => old.filter((_, i) => i !== index))}>Remove line</button>}
                </div>)}
              </div>
              <Input label="Expected delivery date" type="date" value={purchaseForm.expected_delivery_date} onChange={(value) => setPurchaseForm((old) => ({ ...old, expected_delivery_date: value }))} />
              <label className="field"><span>Order notes</span><textarea rows={2} maxLength={2000} value={purchaseForm.notes} onChange={(event) => setPurchaseForm((old) => ({ ...old, notes: event.target.value }))} /></label>
              <button className="primary" disabled={busy || !suppliers.some((supplier) => supplier.id === purchaseForm.supplier_id && supplier.is_active) || !locations.some((location) => location.id === purchaseForm.location_id && location.is_active) || !purchaseLines.length || purchaseLines.some((line) => !products.some((product) => product.id === line.product_id && product.is_active)) || new Set(purchaseLines.map((line) => line.product_id)).size !== purchaseLines.length}>Create draft purchase order</button>
            </form>
          </section>
          <section className="panel" style={{ gridColumn: "1 / -1" }}>
            <div className="pos-heading"><div><p className="eyebrow">PURCHASING WORKFLOW</p><h3>Purchase orders</h3></div><span className="tag">{purchaseOrders.length} shown</span></div>
            {!purchaseOrders.length && <p className="muted">No purchase orders yet. Create a draft order above.</p>}
            <div className="stack">
              {purchaseOrders.map((order) => <article className="role" key={order.id}>
                <div className="pos-heading"><div><b>{order.po_number}</b><small>{order.supplier_name} · {locations.find((location) => location.id === order.location_id)?.name ?? "Delivery location"} · {order.expected_delivery_date ? "Due " + new Date(order.expected_delivery_date + "T00:00:00").toLocaleDateString("en-GB") : "No due date"}</small></div><span className="tag">{order.status.replaceAll("_", " ")}</span></div>
                <div className="stack">
                  {order.lines.map((line) => {
                    const remaining = Math.max(0, Number(line.ordered_quantity) - Number(line.received_quantity));
                    return <div className="list-row" key={line.id}>
                      <div><b>{line.product_name}</b><small>Ordered {line.ordered_quantity} · Received {line.received_quantity} · Remaining {remaining} · Unit cost {formatMoney(line.unit_cost_minor, order.currency_code)}</small></div>
                      {["ordered", "partially_received"].includes(order.status) && <label className="field"><span>Receive now</span><input type="number" min={0} max={remaining} step="0.001" value={receivingQuantities[line.id] ?? ""} onChange={(event) => setReceivingQuantities((old) => ({ ...old, [line.id]: event.target.value }))} placeholder="0" /></label>}
                    </div>;
                  })}
                </div>
                <div className="pos-actions">
                  {order.status === "draft" && <button className="secondary" type="button" onClick={() => void issuePurchaseOrder(order)} disabled={busy}>Issue order</button>}
                  {["ordered", "partially_received"].includes(order.status) && <button className="primary" type="button" onClick={() => void receivePurchaseOrder(order)} disabled={busy || !order.lines.some((line) => Number(receivingQuantities[line.id] ?? 0) > 0)}>Record delivery</button>}
                </div>
              </article>)}
            </div>
          </section>
        </div>}


        {section === "invoices" && <div className="columns">
          <section className="panel">
            <div className="pos-heading"><div><p className="eyebrow">SUPPLIER ACCOUNTS</p><h3>Record supplier invoice</h3></div><button className="quiet" type="button" onClick={() => void loadSupplierInvoices()} disabled={busy}>Refresh</button></div>
            <p className="muted">Record the supplier's invoice and optionally match its lines to goods already received. This does not make a payment or change stock.</p>
            <form className="stack" onSubmit={createSupplierInvoice}>
              <label className="field"><span>Supplier</span><select value={invoiceForm.supplier_id} onChange={(event) => setInvoiceForm((old) => ({ ...old, supplier_id: event.target.value, purchase_order_id: "" }))} required>
                <option value="">Choose supplier</option>{suppliers.filter((supplier) => supplier.is_active).map((supplier) => <option key={supplier.id} value={supplier.id}>{supplier.name}</option>)}
              </select></label>
              <label className="field"><span>Match to purchase order (optional)</span><select value={invoiceForm.purchase_order_id} onChange={(event) => setInvoiceForm((old) => ({ ...old, purchase_order_id: event.target.value }))}>
                <option value="">No purchase order match</option>{purchaseOrders.filter((order) => order.supplier_id === invoiceForm.supplier_id && ["partially_received", "received"].includes(order.status)).map((order) => <option key={order.id} value={order.id}>{order.po_number} · {order.status.replaceAll("_", " ")}</option>)}
              </select></label>
              <Input label="Supplier invoice number" value={invoiceForm.invoice_number} onChange={(value) => setInvoiceForm((old) => ({ ...old, invoice_number: value }))} required />
              <Input label="Invoice date" type="date" value={invoiceForm.invoice_date} onChange={(value) => setInvoiceForm((old) => ({ ...old, invoice_date: value }))} required />
              <Input label="Due date" type="date" value={invoiceForm.due_date} onChange={(value) => setInvoiceForm((old) => ({ ...old, due_date: value }))} />
              <Input label={"Gross total printed on supplier invoice (" + (selectedBusiness?.currency_code ?? "GBP") + ")"} type="number" min={0} step="0.01" value={invoiceForm.supplier_gross_total} onChange={(value) => setInvoiceForm((old) => ({ ...old, supplier_gross_total: value }))} />
              <div className="divider"><div className="pos-heading"><b>Invoice lines</b><button className="quiet" type="button" onClick={() => setInvoiceLines((old) => [...old, { product_id: "", quantity: "1", unit_cost: "0.00", tax_rate: "20", match_purchase_order: false }])} disabled={busy || invoiceLines.length >= 300}>Add line</button></div>
                {invoiceLines.map((line, index) => {
                  const po = purchaseOrders.find((order) => order.id === invoiceForm.purchase_order_id);
                  const poLine = po?.lines.find((item) => item.product_id === line.product_id);
                  const available = poLine ? Math.max(0, Number(poLine.received_quantity)) : 0;
                  return <div className="stack divider" key={index}>
                    <label className="field"><span>Product {index + 1}</span><select value={line.product_id} onChange={(event) => setInvoiceLines((old) => old.map((item, i) => i === index ? { ...item, product_id: event.target.value, match_purchase_order: false } : item))} required>
                      <option value="">Choose product</option>{products.filter((product) => product.is_active && (!invoiceLines.some((item, i) => i !== index && item.product_id === product.id))).map((product) => <option key={product.id} value={product.id}>{product.name}{product.sku ? " · " + product.sku : ""}</option>)}
                    </select></label>
                    <Input label="Quantity invoiced" type="number" min={0.001} step="0.001" value={line.quantity} onChange={(value) => setInvoiceLines((old) => old.map((item, i) => i === index ? { ...item, quantity: value } : item))} required />
                    <Input label={"Unit cost (" + (selectedBusiness?.currency_code ?? "GBP") + ")"} type="number" min={0} step="0.01" value={line.unit_cost} onChange={(value) => setInvoiceLines((old) => old.map((item, i) => i === index ? { ...item, unit_cost: value } : item))} required />
                    <Input label="VAT rate (%)" type="number" min={0} max={100} step="0.01" value={line.tax_rate} onChange={(value) => setInvoiceLines((old) => old.map((item, i) => i === index ? { ...item, tax_rate: value } : item))} required />
                    {invoiceForm.purchase_order_id && poLine && <label className="check"><input type="checkbox" checked={line.match_purchase_order} onChange={(event) => setInvoiceLines((old) => old.map((item, i) => i === index ? { ...item, match_purchase_order: event.target.checked } : item))} /><span><b>Match to received purchase order</b><small>Received total: {available} · PO unit cost: {formatMoney(poLine.unit_cost_minor, po?.currency_code)} · Server checks remaining uninvoiced quantity</small></span></label>}
                    {invoiceLines.length > 1 && <button className="quiet danger" type="button" onClick={() => setInvoiceLines((old) => old.filter((_, i) => i !== index))}>Remove line</button>}
                  </div>;
                })}
              </div>
              <div className="divider">
                <p className="eyebrow">CALCULATED INVOICE TOTAL</p>
                {(() => {
                  const totals = invoiceLines.reduce((result, line) => {
                    const quantity = Number(line.quantity);
                    const unitCost = Number(line.unit_cost);
                    const vatRate = Number(line.tax_rate);
                    if (!Number.isFinite(quantity) || quantity <= 0 || !Number.isFinite(unitCost) || unitCost < 0 || !Number.isFinite(vatRate) || vatRate < 0 || vatRate > 100) return result;
                    const net = Math.round(quantity * Math.round(unitCost * 100));
                    const tax = Math.round(net * vatRate / 100);
                    return { net: result.net + net, tax: result.tax + tax };
                  }, { net: 0, tax: 0 });
                  return <div className="stack">
                    <div className="pos-heading"><span>Net</span><b>{formatMoney(totals.net, selectedBusiness?.currency_code ?? "GBP")}</b></div>
                    <div className="pos-heading"><span>VAT</span><b>{formatMoney(totals.tax, selectedBusiness?.currency_code ?? "GBP")}</b></div>
                    <div className="pos-heading"><b>Total</b><b>{formatMoney(totals.net + totals.tax, selectedBusiness?.currency_code ?? "GBP")}</b></div>
                  </div>;
                })()}
                <small className="muted">Totals are calculated from the entered line quantities, unit costs and VAT rates. The API recalculates and stores the authoritative amounts.</small>
              </div>
              <label className="field"><span>Notes</span><textarea rows={2} maxLength={2000} value={invoiceForm.notes} onChange={(event) => setInvoiceForm((old) => ({ ...old, notes: event.target.value }))} /></label>
              <button className="primary" disabled={busy || !suppliers.some((supplier) => supplier.id === invoiceForm.supplier_id && supplier.is_active) || !invoiceForm.invoice_number.trim() || !invoiceForm.invoice_date || !invoiceLines.length || invoiceLines.some((line) => !products.some((product) => product.id === line.product_id && product.is_active))}>Record supplier invoice</button>
            </form>
          </section>
          <section className="panel">
            <div className="pos-heading"><div><p className="eyebrow">INVOICE REGISTER</p><h3>Supplier invoices</h3></div><span className="tag">{supplierInvoices.length} shown</span></div>
            {!supplierInvoices.length && <p className="muted">No supplier invoices recorded yet.</p>}
            <div className="stack">
              {supplierInvoices.map((invoice) => <article className="role" key={invoice.id}>
                <div className="pos-heading"><div><b>{invoice.invoice_number}</b><small>{invoice.supplier_name} · {new Date(invoice.invoice_date + "T00:00:00").toLocaleDateString("en-GB")}{invoice.due_date ? " · Due " + new Date(invoice.due_date + "T00:00:00").toLocaleDateString("en-GB") : ""}</small></div><span className="tag">{invoice.status.replaceAll("_", " ")}</span></div>
                <div className="pos-heading"><b>{formatMoney(invoice.gross_total_minor, invoice.currency_code)}</b><small>Net {formatMoney(invoice.net_total_minor, invoice.currency_code)} · VAT {formatMoney(invoice.tax_total_minor, invoice.currency_code)}</small></div>
                <small>Payment: {invoice.payment_status.replaceAll("_", " ")} · Paid {formatMoney(invoice.paid_total_minor, invoice.currency_code)} · Outstanding {formatMoney(invoice.outstanding_minor, invoice.currency_code)}</small>
                {invoice.supplier_stated_gross_minor !== null && <small>Supplier stated: {formatMoney(invoice.supplier_stated_gross_minor, invoice.currency_code)} · Difference: {formatMoney(invoice.gross_total_minor - invoice.supplier_stated_gross_minor, invoice.currency_code)}{invoice.gross_total_minor === invoice.supplier_stated_gross_minor ? " · Totals agree" : " · Review discrepancy"}</small>}
                {invoice.purchase_order_id && <small>Purchase order: {purchaseOrders.find((order) => order.id === invoice.purchase_order_id)?.po_number ?? "Linked purchase order"}</small>}
                <div className="pos-actions"><button className="quiet" type="button" onClick={() => void viewSupplierInvoice(invoice.id)} disabled={busy}>View matching details</button></div>
              </article>)}
            </div>
            {selectedInvoice && <div className="divider">
              <div className="pos-heading"><div><p className="eyebrow">RECONCILIATION DETAILS</p><h4>{selectedInvoice.invoice_number}</h4></div><button className="quiet" type="button" onClick={() => setSelectedInvoice(null)}>Close</button></div>
              {selectedInvoice.lines.map((line) => <div className="list-row" key={line.id}>
                <div><b>{line.product_name}</b><small>Qty {line.quantity_milli / 1000} · Unit cost {formatMoney(line.unit_cost_minor, selectedInvoice.currency_code)} · {line.matched ? "Matched to received goods" : "Not matched to a purchase order"}</small></div>
                <div><b>{line.unit_cost_variance_minor === null ? "—" : formatMoney(line.unit_cost_variance_minor, selectedInvoice.currency_code)}</b><small>{line.unit_cost_variance_minor === null ? "No PO price comparison" : line.unit_cost_variance_minor > 0 ? "Above PO unit cost" : line.unit_cost_variance_minor < 0 ? "Below PO unit cost" : "Matches PO unit cost"}</small></div>
              </div>)}
              <div className="divider">
                <p className="eyebrow">PAYMENT HISTORY</p>
                <div className="pos-heading"><span>Invoice total</span><b>{formatMoney(selectedInvoice.gross_total_minor, selectedInvoice.currency_code)}</b></div>
                <div className="pos-heading"><span>Paid to date</span><b>{formatMoney(selectedInvoice.paid_total_minor, selectedInvoice.currency_code)}</b></div>
                <div className="pos-heading"><span>Outstanding</span><b>{formatMoney(selectedInvoice.outstanding_minor, selectedInvoice.currency_code)}</b></div>
                {invoicePayments.map((payment) => <div className="list-row" key={payment.id}>
                  <div><b>{formatMoney(payment.amount_minor, selectedInvoice.currency_code)}</b><small>{new Date(payment.payment_date + "T00:00:00").toLocaleDateString("en-GB")} · {payment.method.replaceAll("_", " ")}{payment.reference ? " · " + payment.reference : ""}</small>{payment.notes && <small>{payment.notes}</small>}</div>
                </div>)}
                {!invoicePayments.length && <p className="muted">No payments recorded.</p>}
              </div>
              {selectedInvoice.outstanding_minor > 0 && <form className="stack divider" onSubmit={recordSupplierPayment}>
                <p className="eyebrow">RECORD PAYMENT</p>
                <p className="muted">This records a payment already made. It does not send money or connect to your bank.</p>
                <Input label={"Amount (" + selectedInvoice.currency_code + ")"} type="number" min={0.01} step="0.01" value={paymentForm.amount} onChange={(value) => setPaymentForm((old) => ({ ...old, amount: value }))} required />
                <Input label="Payment date" type="date" value={paymentForm.payment_date} onChange={(value) => setPaymentForm((old) => ({ ...old, payment_date: value }))} required />
                <label className="field"><span>Payment method</span><select value={paymentForm.method} onChange={(event) => setPaymentForm((old) => ({ ...old, method: event.target.value }))}>
                  <option value="bank_transfer">Bank transfer</option><option value="cash">Cash</option><option value="card">Card</option><option value="cheque">Cheque</option><option value="other">Other</option>
                </select></label>
                <Input label="Bank / payment reference (optional)" value={paymentForm.reference} onChange={(value) => setPaymentForm((old) => ({ ...old, reference: value }))} />
                <label className="field"><span>Notes (optional)</span><textarea rows={2} maxLength={2000} value={paymentForm.notes} onChange={(event) => setPaymentForm((old) => ({ ...old, notes: event.target.value }))} /></label>
                <button className="primary" disabled={busy || !paymentForm.amount.trim() || !paymentForm.payment_date}>Record payment</button>
              </form>}
            </div>}
          </section>
        </div>}
\n        {section === "inventory" && <div className="columns">
          <section className="panel">
            <p className="eyebrow">INVENTORY CONTROL</p><h3>Stock operations</h3>
            <p className="muted">Choose a location to review stock, receive deliveries, transfer items and perform a stocktake. All changes are recorded in the stock movement ledger.</p>
            <label className="field"><span>Stock location</span><select value={stockLocationId} onChange={(event) => setStockLocationId(event.target.value)}>
              <option value="">Choose a location</option>
              {locations.filter((location) => location.is_active).map((location) => <option key={location.id} value={location.id}>{location.name}</option>)}
            </select></label>
            <div className="pos-actions"><button className="secondary" onClick={() => void loadStockBalances()} disabled={busy || !stockLocationId}>Refresh balances</button><button className="primary" onClick={() => void startStockCount()} disabled={busy || !stockLocationId}>Start stocktake</button></div>
            <h4>Current stock</h4>
            {!stockLocationId ? <p className="muted">Select a location to view its stock balances.</p> : stockBalances.length ? <div className="stack">
              {stockBalances.map((item) => <div className="list-row" key={item.product_id}>
                <div><b>{item.product_name}</b><small>{item.sku || "No SKU"}</small></div>
                <strong>{item.quantity}</strong>
              </div>)}
            </div> : <p className="muted">No active products or stock balances found for this location.</p>}
          </section>
          <section className="panel">
            <p className="eyebrow">GOODS RECEIVING</p><h3>Receive stock</h3>
            <p className="muted">Record a supplier delivery or other incoming stock against the selected location.</p>
            <label className="field"><span>Product</span><select value={receiptProductId} onChange={(event) => setReceiptProductId(event.target.value)}>
              <option value="">Choose a product</option>
              {products.filter((product) => product.is_active).map((product) => <option key={product.id} value={product.id}>{product.name}{product.sku ? " · " + product.sku : ""}</option>)}
            </select></label>
            <Input label="Quantity received" value={receiptQuantity} onChange={setReceiptQuantity} type="number" min={0.001} step="0.001" />
            <Input label="Delivery note (optional)" value={receiptNote} onChange={setReceiptNote} />
            <button className="primary" onClick={() => void receiveStock()} disabled={busy || !stockLocationId || !receiptProductId || !receiptQuantity.trim()}>Record goods received</button>
            <div className="divider" />
            <p className="eyebrow">LOCATION TRANSFER</p><h3>Transfer stock</h3>
            <label className="field"><span>Product</span><select value={transferProductId} onChange={(event) => setTransferProductId(event.target.value)}>
              <option value="">Choose a product</option>
              {products.filter((product) => product.is_active).map((product) => <option key={product.id} value={product.id}>{product.name}{product.sku ? " · " + product.sku : ""}</option>)}
            </select></label>
            <label className="field"><span>Destination location</span><select value={transferDestinationId} onChange={(event) => setTransferDestinationId(event.target.value)}>
              <option value="">Choose destination</option>
              {locations.filter((location) => location.is_active && location.id !== stockLocationId).map((location) => <option key={location.id} value={location.id}>{location.name}</option>)}
            </select></label>
            <Input label="Quantity to transfer" value={transferQuantity} onChange={setTransferQuantity} type="number" min={0.001} step="0.001" />
            <Input label="Transfer note (optional)" value={transferNote} onChange={setTransferNote} />
            <button className="secondary" onClick={() => void transferStock()} disabled={busy || !stockLocationId || !transferDestinationId || !transferProductId || !transferQuantity.trim()}>Transfer stock</button>
          </section>
          <section className="panel">
            <p className="eyebrow">STOCKTAKING</p><h3>{stockCount ? "Count " + stockCount.id.slice(0, 8) : "Active stocktake"}</h3>
            <p className="muted">Count physical quantities. On completion, any variance is posted as an immutable stock movement.</p>
            {stockCount && <>
              <p className="fine">Status: {stockCount.status} · {stockCount.lines.length} products · Location {locations.find((location) => location.id === stockCount.location_id)?.name ?? stockCount.location_id}</p>
              <div className="stack">
                {stockCount.lines.map((line) => <div className="list-row" key={line.product_id}>
                  <div><b>{line.product_name}</b><small>{line.sku || "No SKU"} · Expected {line.expected_quantity} · {line.barcode || "No primary barcode"}</small></div>
                  <label className="field"><span>Counted</span><input type="number" min="0" step="0.001" value={line.counted_quantity ?? ""} disabled={busy || stockCount.status !== "open"} onChange={(event) => setStockCount((old) => old ? { ...old, lines: old.lines.map((item) => item.product_id === line.product_id ? { ...item, counted_quantity: event.target.value } : item) } : old)} /></label>
                </div>)}
                {!stockCount.lines.length && <p className="muted">There are no active products to count at this location.</p>}
              </div>
              {stockCount.status === "open" && <div className="pos-actions"><button className="secondary" onClick={() => void saveStockCount()} disabled={busy || !stockCount.lines.length}>Save counts</button><button className="primary" onClick={() => void completeStockCount()} disabled={busy || !stockCount.lines.length}>Complete stocktake</button></div>}
            </>}
          </section>
        </div>}

        {section === "business" && <div className="columns">
          <section className="panel">
            <p className="eyebrow">BUSINESS PROFILE</p><h3>Legal and trading details</h3>
            <label className="field"><span>Select business</span><select value={businessId} onChange={(event) => { setBusinessId(event.target.value); setBusinessForm({ legal_name: "", trading_name: "", company_number: "", vat_number: "", country_code: "GB", currency_code: "GBP", timezone: "Europe/London" }); }}><option value="">Choose a business</option>{businesses.map((item) => <option key={item.id} value={item.id}>{item.trading_name || item.legal_name}</option>)}</select></label>
            {selectedBusiness && <form className="stack form-space" onSubmit={saveBusiness}>
              <Input label="Legal business name" value={businessForm.legal_name || selectedBusiness.legal_name} onChange={(v) => setBusinessForm((s) => ({ ...s, legal_name: v }))} required />
              <Input label="Trading name" value={businessForm.trading_name || selectedBusiness.trading_name || ""} onChange={(v) => setBusinessForm((s) => ({ ...s, trading_name: v }))} />
              <Input label="Company number" value={businessForm.company_number || selectedBusiness.company_number || ""} onChange={(v) => setBusinessForm((s) => ({ ...s, company_number: v }))} />
              <Input label="VAT number" value={businessForm.vat_number || selectedBusiness.vat_number || ""} onChange={(v) => setBusinessForm((s) => ({ ...s, vat_number: v }))} />
              <Input label="Country code" value={businessForm.country_code} onChange={(v) => setBusinessForm((s) => ({ ...s, country_code: v.toUpperCase() }))} required />
              <Input label="Currency code" value={businessForm.currency_code} onChange={(v) => setBusinessForm((s) => ({ ...s, currency_code: v.toUpperCase() }))} required />
              <Input label="Timezone" value={businessForm.timezone} onChange={(v) => setBusinessForm((s) => ({ ...s, timezone: v }))} required />
              <button className="primary" disabled={busy}>Save business settings</button>
            </form>}
            <form className="stack divider" onSubmit={createBusiness}><h4>Add another business</h4><Input label="Legal business name" value={newBusinessName} onChange={setNewBusinessName} required /><button className="secondary" disabled={busy}>Create business (GB / GBP)</button></form>
          </section>
          <section className="panel">
            <p className="eyebrow">LOCATIONS</p><h3>Business locations</h3>
            {locations.map((location) => <div className="list-row" key={location.id}><div><b>{location.name}</b><small>{location.location_code || "No code"} · {location.is_active ? "Active" : "Inactive"}</small></div><button className="quiet" disabled={busy} onClick={() => void changeLocation(location)}>{location.is_active ? "Deactivate" : "Reactivate"}</button></div>)}
            {!locations.length && <p className="muted">No locations found for this business.</p>}
            <form className="stack divider" onSubmit={createLocation}><h4>Add a location</h4><Input label="Location name" value={locationName} onChange={setLocationName} required /><Input label="Location code (optional)" value={locationCode} onChange={setLocationCode} /><label className="field"><span>Address JSON</span><textarea rows={4} value={locationAddress} onChange={(event) => setLocationAddress(event.target.value)} /></label><button className="secondary" disabled={busy || !businessId}>Add location</button></form>
          </section>
        </div>}

        {section === "staff" && <div className="columns">
          <section className="panel"><p className="eyebrow">TEAM ACCESS</p><h3>Staff members</h3>
            {members.map((member) => <div className="list-row" key={member.membership_id}><div><b>{member.display_name}</b><small>{member.email} · {member.roles.join(", ") || "No role"} · {member.status}</small></div><button className="quiet danger" disabled={busy || member.status !== "active"} onClick={() => void removeMember(member.membership_id)}>Remove</button></div>)}
            {!members.length && <p className="muted">No staff list available, or this account lacks staff.read permission.</p>}
          </section>
          <section className="panel"><p className="eyebrow">INVITATIONS</p><h3>Invite a team member</h3>
            <form className="stack" onSubmit={invite}><Input label="Email address" type="email" value={inviteEmail} onChange={setInviteEmail} required /><button className="primary" disabled={busy}>Create invitation</button></form>
            {token && <div className="token"><b>Invitation token — shown once</b><code>{token}</code><p>Send this token to the invited person over a secure channel. Email delivery is not configured.</p><button className="quiet" onClick={() => void navigator.clipboard?.writeText(token)}>Copy token</button></div>}
            <div className="divider"><h4>Recent invitations</h4>{invitations.map((item) => <div className="list-row" key={item.id}><div><b>{item.email}</b><small>{item.status} · expires {new Date(item.expires_at).toLocaleDateString("en-GB")}</small></div>{item.status === "pending" && <button className="quiet danger" onClick={() => void revokeInvitation(item.id)} disabled={busy}>Revoke</button>}</div>)}</div>
          </section>
        </div>}

        {section === "roles" && <div className="columns">
          <section className="panel"><p className="eyebrow">ACCESS CONTROL</p><h3>Existing roles</h3>
            {roles.map((role) => <article className="role" key={role.id}><div><b>{role.display_name}</b><span className="tag">{role.is_system ? "Built-in" : "Custom"}</span></div><small>{role.key}</small><p>{role.permissions.join(" · ") || "No permissions"}</p></article>)}
            {!roles.length && <p className="muted">Roles unavailable or roles.manage permission required.</p>}
          </section>
          <section className="panel"><p className="eyebrow">CUSTOM ROLE</p><h3>Create a role</h3>
            <form className="stack" onSubmit={createRole}><Input label="Role key (lowercase)" value={roleKey} onChange={(v) => setRoleKey(v.toLowerCase().replaceAll(" ", "-"))} required /><Input label="Display name" value={roleName} onChange={setRoleName} required />
              <div className="permissions"><b>Permissions</b>{permissions.map((permission) => <label className="check" key={permission.key}><input type="checkbox" checked={rolePermissions.includes(permission.key)} onChange={(event) => setRolePermissions((old) => event.target.checked ? [...old, permission.key] : old.filter((key) => key !== permission.key))} /><span><b>{permission.key}</b><small>{permission.description}</small></span></label>)}</div>
              <button className="primary" disabled={busy}>Create custom role</button>
            </form>
          </section>
        </div>}
      </>}
      <footer className="footer">TomOS POS · Early development · Not for live payment processing or tax submissions.</footer>
    </section>
  </main>;
}
